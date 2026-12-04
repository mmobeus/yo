//! The yo API over a pipe to a `yo _api` it starts (phase 6), then over the
//! daemon's Unix socket (phase 7).
//!
//! Both ends of the pipe are here: [`Client`], the [`Api`] that sends each
//! call, and [`serve`], which `yo _api` runs over an implementation (yo-local)
//! on its stdin and stdout. A line of JSON each way: a [`Call`], then its
//! [`Reply`], one at a time.

use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use yo_proto::{
    Api, Call, Done, Down, Error, Filter, History, Listing, Message, MessageFilter, Preview, Reply,
    Start, StartOptions, Sweep,
};

#[cfg(test)]
mod tests;

/// Serves `api` on `input` and `output` until `input` ends: each line a
/// [`Call`], answered by a line with its [`Reply`]. A line that isn't a
/// call is answered with an error, and the next one is read.
pub fn serve(api: &mut dyn Api, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Call>(&line) {
            Ok(call) => call.on(api),
            Err(e) => Reply::Error(Error(format!("not a call this yo knows: {e}"))),
        };
        serde_json::to_writer(&mut output, &reply)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

/// The yo API in another process, over its stdin and stdout.
pub struct Client {
    /// The `yo` to start as `yo _api`, again whenever the last one has
    /// gone. `None`: the pipe it was given, and nothing to start.
    yo: Option<PathBuf>,
    pipe: Option<Pipe>,
}

struct Pipe {
    reader: Box<dyn BufRead + Send>,
    writer: Box<dyn Write + Send>,
    child: Option<Child>,
}

impl Client {
    /// The API in `yo _api`, run from `yo`: started on the first call, and
    /// again on the call after it exits.
    pub fn spawn(yo: PathBuf) -> Client {
        Client {
            yo: Some(yo),
            pipe: None,
        }
    }

    /// The API at the other end of `reader` and `writer`, a [`serve`]
    /// already running there. Once that ends, every call fails.
    pub fn over(
        reader: impl BufRead + Send + 'static,
        writer: impl Write + Send + 'static,
    ) -> Client {
        Client {
            yo: None,
            pipe: Some(Pipe {
                reader: Box::new(reader),
                writer: Box::new(writer),
                child: None,
            }),
        }
    }

    fn call(&mut self, call: &Call) -> Result<Reply, Error> {
        if self.pipe.is_none() {
            self.pipe = Some(self.launch()?);
        }
        let Some(pipe) = self.pipe.as_mut() else {
            return Err(Error("yo _api isn't running".into()));
        };
        match pipe.exchange(call) {
            Ok(reply) => Ok(reply),
            Err(e) => {
                // A call isn't sent again: it may have done its work before
                // the pipe broke (a message typed, a session started). The
                // next call starts a new `yo _api`.
                if let Some(mut pipe) = self.pipe.take() {
                    pipe.close();
                }
                Err(Error(format!("lost yo _api: {e}")))
            }
        }
    }

    fn launch(&self) -> Result<Pipe, Error> {
        let Some(yo) = &self.yo else {
            return Err(Error("yo _api has gone".into()));
        };
        let mut child = Command::new(yo)
            .arg("_api")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| Error(format!("can't start {} _api: {e}", yo.display())))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error(format!("can't start {} _api", yo.display())));
        };
        Ok(Pipe {
            reader: Box::new(BufReader::new(stdout)),
            writer: Box::new(stdin),
            child: Some(child),
        })
    }
}

impl Pipe {
    fn exchange(&mut self, call: &Call) -> io::Result<Reply> {
        let mut line = serde_json::to_vec(call)?;
        line.push(b'\n');
        self.writer.write_all(&line)?;
        self.writer.flush()?;
        let mut answer = String::new();
        if self.reader.read_line(&mut answer)? == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "it exited"));
        }
        Ok(serde_json::from_str(&answer)?)
    }

    /// Ends its `yo _api`: the end of its input is its cue to exit.
    fn close(&mut self) {
        // Dropping the writer closes the child's stdin.
        self.writer = Box::new(io::sink());
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Some(mut pipe) = self.pipe.take() {
            pipe.close();
        }
    }
}

/// What was asked for, from `reply`; a reply of another kind is an error.
macro_rules! expect {
    ($reply:expr, $kind:ident) => {
        match $reply? {
            Reply::$kind(v) => Ok(v),
            Reply::Error(e) => Err(e),
            other => Err(Error(format!(
                "yo _api answered {} with {other:?}",
                stringify!($kind)
            ))),
        }
    };
}

impl Api for Client {
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error> {
        let filter = filter.clone();
        expect!(self.call(&Call::Sessions { filter }), Listing)
    }

    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        let key = key.to_string();
        expect!(self.call(&Call::Focus { key }), Done)
    }

    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error> {
        let (key, text) = (key.to_string(), text.to_string());
        expect!(self.call(&Call::Send { key, text }), Done)
    }

    fn resume(&mut self, key: &str) -> Result<Done, Error> {
        let key = key.to_string();
        expect!(self.call(&Call::Resume { key }), Done)
    }

    fn down_preview(&mut self, down: &Down) -> Result<Preview, Error> {
        let down = down.clone();
        expect!(self.call(&Call::DownPreview { down }), Preview)
    }

    fn down(&mut self, down: &Down) -> Result<Done, Error> {
        let down = down.clone();
        expect!(self.call(&Call::Down { down }), Done)
    }

    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        expect!(self.call(&Call::SweepPreview), Sweep)
    }

    fn sweep(&mut self, paths: &[String]) -> Result<Done, Error> {
        let paths = paths.to_vec();
        expect!(self.call(&Call::Sweep { paths }), Done)
    }

    fn start_options(&mut self) -> Result<StartOptions, Error> {
        expect!(self.call(&Call::StartOptions), StartOptions)
    }

    fn start(&mut self, start: &Start) -> Result<Done, Error> {
        let start = start.clone();
        expect!(self.call(&Call::Start { start }), Done)
    }

    fn messages(&mut self, select: &MessageFilter) -> Result<Vec<Message>, Error> {
        let select = select.clone();
        expect!(self.call(&Call::Messages { select }), Messages)
    }

    fn history(&mut self, key: &str) -> Result<History, Error> {
        let key = key.to_string();
        expect!(self.call(&Call::History { key }), History)
    }
}
