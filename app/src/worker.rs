//! The app's side of the yo API, with nothing Tauri in it: a thread that
//! owns the API (a `yo _api`, through yo-client), looks at the sessions
//! every so often, and makes the calls the UI asks for in between.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::Serialize;
use yo_proto::{Api, Error, Filter, Listing};

#[cfg(test)]
mod tests;

/// What a look at the sessions gave, as the UI gets it: the listing, or
/// why there isn't one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Look {
    pub listing: Option<Listing>,
    pub error: Option<String>,
}

impl From<Result<Listing, Error>> for Look {
    fn from(r: Result<Listing, Error>) -> Look {
        match r {
            Ok(listing) => Look {
                listing: Some(listing),
                error: None,
            },
            Err(e) => Look {
                listing: None,
                error: Some(e.0),
            },
        }
    }
}

impl Look {
    /// The menu bar's title: `yo`, then how many sessions need you, if
    /// any; `yo ?` when yo couldn't be asked.
    pub fn title(&self) -> String {
        match (&self.listing, &self.error) {
            (Some(l), _) if l.needs_you > 0 => format!("yo {}", l.needs_you),
            (Some(_), _) => "yo".into(),
            (None, Some(_)) => "yo ?".into(),
            (None, None) => "yo".into(),
        }
    }
}

type Job = Box<dyn FnOnce(&mut dyn Api) + Send>;

/// The thread that owns the API. Dropped, the thread ends once it's done
/// with what it's doing.
pub struct Worker {
    jobs: Sender<Job>,
}

impl Worker {
    /// Starts the thread: it looks at once, then every `every`, handing
    /// each look to `seen`, and makes calls (from [`Worker::call`]) in
    /// between.
    pub fn start(
        mut api: Box<dyn Api>,
        every: Duration,
        mut seen: impl FnMut(Look) + Send + 'static,
    ) -> Worker {
        let (jobs, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            loop {
                seen(api.sessions(&Filter::default()).into());
                let next = Instant::now() + every;
                loop {
                    match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                        Ok(job) => job(&mut *api),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        });
        Worker { jobs }
    }

    /// Makes `f`'s call on the API, after what's ahead of it, and waits
    /// for what it gave.
    pub fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut dyn Api) -> T + Send + 'static,
    ) -> Result<T, Error> {
        let (tx, rx) = mpsc::channel();
        let job: Job = Box::new(move |api| {
            let _ = tx.send(f(api));
        });
        let gone = || Error("the app's link to yo has stopped".into());
        self.jobs.send(job).map_err(|_| gone())?;
        rx.recv().map_err(|_| gone())
    }
}

/// The `yo` to run as `yo _api`: the one beside the bundle `exe` is in
/// (`DIR/yo.app/Contents/MacOS/yo-app` runs `DIR/yo`), so the two are the
/// same version; else the first `yo` on `PATH`.
pub fn yo_beside(exe: Option<&Path>) -> PathBuf {
    exe.and_then(|exe| {
        let mut up = exe.ancestors();
        let bundle = up.nth(3)?;
        let dir = up.next()?;
        let yo = dir.join("yo");
        (bundle.extension()? == "app" && yo.is_file()).then_some(yo)
    })
    .unwrap_or_else(|| PathBuf::from("yo"))
}
