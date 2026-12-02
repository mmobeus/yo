//! yo's own Codex app-server, which runs Codex's background sessions (see
//! "Background sessions" in the design). Checked against Codex 0.172.0:
//!
//! - **One per machine**, started on demand and left running:
//!   `codex app-server --listen unix://PATH`, detached, with the login's
//!   variables only ([`crate::runner::login_env`]), so its threads don't
//!   inherit the tab or session yo was run from. It isn't Codex's managed
//!   daemon, which yo keeps out of.
//! - **Its files** are in `$XDG_STATE_HOME/yo/codex/` (mode `0700`):
//!   `server.sock`, and `server.json` (its pid and the command it runs),
//!   which tells it from Codex's own daemon ([`server_pid`]).
//! - **The socket:** Codex always makes `PATH` a symlink to a socket in
//!   `/tmp/codex-daemon-UID/` (a socket path has a length limit), however
//!   short `PATH` is, and removes both when it exits. So before connecting
//!   yo checks the link leads to a socket owned by the user, `0600` or
//!   tighter, in a directory owned by the user that no one else can enter
//!   ([`check_socket`]): another user's socket there would see every
//!   message yo sends.
//! - **The protocol:** JSON-RPC over WebSocket (`crate::ws`), opened with
//!   `initialize`, whose answer names the server's version in its
//!   `userAgent`. yo uses as little of it as it can: `thread/start`,
//!   `turn/start`, `turn/steer`, `thread/resume`, `thread/read`,
//!   `thread/loaded/list` and `turn/interrupt`. Requests the server makes
//!   of yo (approvals) are left for the TUI to answer.
//! - **Matching the TUI:** a server older or newer than the `codex` the
//!   TUI runs, or started with another command, is restarted, but only when
//!   it has no thread loaded; until then, yo uses it as it is and says so,
//!   or refuses one started with another command ([`connect`]). Stopping a
//!   turn takes the server as it is ([`attach`]).
//! - **Threads unload** about 60s after their last client leaves, when
//!   they're idle (a turn runs to its end with none). They load again for
//!   the next client that asks for them.

use std::fs;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::harness::shell_word;
use crate::paths::Paths;
use crate::sys::{CommandSpec, Signal, Socket, Sys};
use crate::{Error, Result};

/// How long a request waits for its answer.
const CALL_WAIT: Duration = Duration::from_secs(30);
/// How long a new server has to start listening, or an old one to exit.
const START_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(250);

/// yo's server's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub dir: PathBuf,
    /// What `--listen` is given: Codex makes it a link to the socket.
    pub sock: PathBuf,
    /// [`About`].
    pub about: PathBuf,
    /// Its output.
    pub log: PathBuf,
}

impl Files {
    pub fn new(sys: &dyn Sys) -> Self {
        let dir = Paths::new(sys).state.join("codex");
        Files {
            sock: dir.join("server.sock"),
            about: dir.join("server.json"),
            log: dir.join("server.log"),
            dir,
        }
    }

    /// The address a client is given: `unix://PATH`.
    pub fn address(&self) -> String {
        format!("unix://{}", self.sock.display())
    }
}

/// What yo knows of the server it started.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub pid: u32,
    /// The command it runs (`codex`, or as configured, without flags).
    pub program: String,
}

fn read_about(f: &Files) -> Option<About> {
    serde_json::from_str(&fs::read_to_string(&f.about).ok()?).ok()
}

/// Whether process `pid` is the app-server listening on `f.sock`.
fn is_server(sys: &dyn Sys, f: &Files, pid: u32) -> bool {
    let sock = f.sock.to_string_lossy();
    sys.procs().command(pid).is_some_and(|c| {
        c.split_whitespace().any(|w| w == "app-server") && c.contains(sock.as_ref())
    })
}

/// The pid of yo's server, while it runs.
pub fn server_pid(sys: &dyn Sys) -> Option<u32> {
    let f = Files::new(sys);
    let a = read_about(&f)?;
    is_server(sys, &f, a.pid).then_some(a.pid)
}

/// Checks `link` (the socket yo listens on, as Codex left it) leads to a
/// socket no one but the user who owns `dir` can reach: a socket (directly,
/// or through one symlink) owned by them with no access for anyone else, in
/// a directory owned by them that no one else can enter. The socket's path.
pub fn check_socket(link: &Path, dir: &Path) -> std::result::Result<PathBuf, String> {
    let owner = fs::metadata(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .uid();
    let meta = fs::symlink_metadata(link).map_err(|e| format!("{}: {e}", link.display()))?;
    let sock = if meta.file_type().is_symlink() {
        let to = fs::read_link(link).map_err(|e| format!("{}: {e}", link.display()))?;
        if to.is_absolute() {
            to
        } else {
            link.parent().unwrap_or(Path::new("/")).join(to)
        }
    } else {
        link.to_path_buf()
    };
    let m = fs::symlink_metadata(&sock).map_err(|e| format!("{}: {e}", sock.display()))?;
    if !m.file_type().is_socket() {
        return Err(format!("{} isn't a socket", sock.display()));
    }
    let private = |m: &fs::Metadata| m.uid() == owner && m.mode() & 0o077 == 0;
    if !private(&m) {
        return Err(format!(
            "{} is open to others (mode {:o}, owner {})",
            sock.display(),
            m.mode() & 0o7777,
            m.uid()
        ));
    }
    let parent = sock.parent().unwrap_or(Path::new("/"));
    let pm = fs::symlink_metadata(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    if !pm.is_dir() || !private(&pm) {
        return Err(format!(
            "{} is open to others (mode {:o}, owner {})",
            parent.display(),
            pm.mode() & 0o7777,
            pm.uid()
        ));
    }
    Ok(sock)
}

/// The directory for yo's server's files, made `0700` (and made so again,
/// if it was loosened).
fn make_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| Error::io(dir, e))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| Error::io(dir, e))
}

/// The version in `codex --version`'s output (`codex-cli 0.172.0`).
fn cli_version(out: &str) -> Option<String> {
    out.split_whitespace()
        .last()
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string)
}

/// The server's version in `initialize`'s `userAgent`
/// (`yo/0.172.0 (Mac OS ...)`).
fn agent_version(ua: &str) -> Option<String> {
    ua.split_whitespace()
        .next()?
        .split_once('/')
        .map(|(_, v)| v.to_string())
        .filter(|v| !v.is_empty())
}

/// A connection to yo's server, opened.
pub struct Client {
    sock: Box<dyn Socket>,
    next: u64,
    /// The server's version, as it said.
    pub version: Option<String>,
}

impl Client {
    /// Connects to `link` (checked first) and opens the protocol.
    fn open(sys: &dyn Sys, f: &Files) -> Result<Client> {
        let sock = check_socket(&f.sock, &f.dir)
            .map_err(|why| Error::Failed(format!("refusing yo's Codex server's socket: {why}")))?;
        let s = sys.connect(&sock).map_err(|e| {
            Error::Failed(format!(
                "couldn't connect to yo's Codex server ({}): {e}",
                f.sock.display()
            ))
        })?;
        let mut c = Client {
            sock: s,
            next: 0,
            version: None,
        };
        let init = c.call(
            "initialize",
            json!({
                "clientInfo": {"name": "yo", "title": "yo", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        c.version = init["userAgent"].as_str().and_then(agent_version);
        c.notify("initialized")?;
        Ok(c)
    }

    fn notify(&mut self, method: &str) -> Result<()> {
        self.sock
            .send(&json!({"method": method}).to_string())
            .map_err(|e| Error::Failed(format!("yo's Codex server: {method}: {e}")))
    }

    /// Makes a request and waits for its answer: its result, or its error
    /// as [`Error::Failed`]. Notifications, and the server's own requests
    /// (approvals, which the TUI answers), are passed over.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        let failed = |why: String| Error::Failed(format!("yo's Codex server: {method}: {why}"));
        self.sock
            .send(&json!({"id": id, "method": method, "params": params}).to_string())
            .map_err(|e| failed(e.to_string()))?;
        let mut waited = Duration::ZERO;
        while waited < CALL_WAIT {
            let Some(text) = self.sock.recv(POLL).map_err(|e| failed(e.to_string()))? else {
                waited += POLL;
                continue;
            };
            let Ok(m) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if m.get("method").is_some() || m["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(e) = m.get("error") {
                return Err(failed(
                    e["message"].as_str().unwrap_or("an error").to_string(),
                ));
            }
            return Ok(m.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(failed("no answer".to_string()))
    }

    /// The threads it has loaded.
    pub fn loaded(&mut self) -> Result<Vec<String>> {
        let r = self.call("thread/loaded/list", json!({}))?;
        Ok(r["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect())
    }
}

/// A connection to yo's server, which runs `program` (the configured
/// command's program, flags left out: shell words from the config, which a
/// shell runs as it runs the command in a tab), started if it isn't
/// running and restarted if it runs
/// another command or another version than `program` reports, when no
/// thread is loaded. `notes`: what the person should know of it.
pub fn connect(sys: &dyn Sys, program: &str, notes: &mut Vec<String>) -> Result<Client> {
    let f = Files::new(sys);
    make_dir(&f.dir)?;
    let want = sys
        .cmd()
        .run(
            &CommandSpec::new("sh")
                .args(["-c".to_string(), format!("{program} --version")])
                .timeout(Duration::from_secs(10)),
        )
        .ok()
        .filter(|o| o.success())
        .and_then(|o| cli_version(&o.text()));
    let running = read_about(&f).filter(|a| is_server(sys, &f, a.pid));
    if let Some(a) = running {
        let mut c = Client::open(sys, &f)?;
        let stale = if a.program != program {
            Some(format!("it runs {}, not {program}", a.program))
        } else {
            match (&c.version, &want) {
                (Some(have), Some(w)) if have != w => {
                    Some(format!("it's {have}, and codex is {w}"))
                }
                _ => None,
            }
        };
        let Some(why) = stale else {
            return Ok(c);
        };
        if !c.loaded()?.is_empty() {
            // Another program is another Codex (another CODEX_HOME, say):
            // its account, trust and sandbox aren't this session's to use.
            if a.program != program {
                return Err(Error::Refused(format!(
                    "yo's Codex server runs {}, not {program}, and has sessions loaded, so it can't restart for this one yet: \
                     try again once they've gone idle (yo sessions), or down them",
                    a.program
                )));
            }
            notes.push(format!(
                "yo's Codex server needs a restart ({why}), but it has sessions loaded: it restarts once they've gone idle"
            ));
            return Ok(c);
        }
        drop(c);
        stop(sys, &f, a.pid)?;
        notes.push(format!("restarted yo's Codex server ({why})"));
    }
    start(sys, &f, program)?;
    Client::open(sys, &f)
}

/// A connection to yo's server as it is, whatever command or version it
/// runs; `None` when it isn't running. For stopping a session's turn,
/// which only the server it's on can do: a server running another command
/// is refused for anything that works in its sessions ([`connect`]), not
/// for this.
pub fn attach(sys: &dyn Sys) -> Result<Option<Client>> {
    let f = Files::new(sys);
    if read_about(&f).is_none_or(|a| !is_server(sys, &f, a.pid)) {
        return Ok(None);
    }
    Client::open(sys, &f).map(Some)
}

/// Ends the server `pid`, and waits for it to go.
fn stop(sys: &dyn Sys, f: &Files, pid: u32) -> Result<()> {
    sys.procs().signal(pid, Signal::Term);
    let mut waited = Duration::ZERO;
    while is_server(sys, f, pid) {
        if waited >= START_WAIT {
            return Err(Error::Failed(format!(
                "yo's Codex server (pid {pid}) didn't exit"
            )));
        }
        sys.sleep(POLL);
        waited += POLL;
    }
    Ok(())
}

/// The command line that starts the server: its pid written first, then
/// `program` run in its place with the login's variables only.
pub fn start_line(sys: &dyn Sys, f: &Files, program: &str) -> String {
    let pid = f.dir.join("server.pid");
    let mut line = format!(
        "echo $$ > {}; exec env -i",
        shell_word(&pid.to_string_lossy())
    );
    for (k, v) in crate::runner::login_env(sys) {
        line.push(' ');
        line.push_str(&shell_word(&format!("{k}={v}")));
    }
    line.push_str(&format!(
        " {program} app-server --listen {} > {} 2>&1",
        shell_word(&f.address()),
        shell_word(&f.log.to_string_lossy())
    ));
    line
}

/// Starts the server, and waits for it to listen.
fn start(sys: &dyn Sys, f: &Files, program: &str) -> Result<()> {
    let pid_file = f.dir.join("server.pid");
    let _ = fs::remove_file(&pid_file);
    // A link left by one that crashed.
    let _ = fs::remove_file(&f.sock);
    let cmd = CommandSpec::new("sh")
        .args(["-c".to_string(), start_line(sys, f, program)])
        .cwd(f.dir.clone());
    sys.cmd()
        .spawn(&cmd)
        .map_err(|e| Error::Failed(format!("couldn't start yo's Codex server: {e}")))?;
    let mut waited = Duration::ZERO;
    loop {
        let pid = fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        if let Some(pid) = pid
            && fs::symlink_metadata(&f.sock).is_ok()
        {
            let about = About {
                pid,
                program: program.to_string(),
            };
            let text = serde_json::to_string(&about).unwrap_or_default();
            fs::write(&f.about, text).map_err(|e| Error::io(&f.about, e))?;
            return Ok(());
        }
        if waited >= START_WAIT {
            return Err(Error::Failed(format!(
                "yo's Codex server didn't start (see {})",
                f.log.display()
            )));
        }
        sys.sleep(POLL);
        waited += POLL;
    }
}

#[cfg(test)]
pub(crate) mod tests;
