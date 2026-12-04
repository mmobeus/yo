//! Approvals from the app: yo's `PermissionRequest` hook asks the app,
//! while it runs, to allow or deny a tool, and waits for its answer (see
//! "Approvals" in the design).
//!
//! - **The socket:** the app listens on
//!   [`Paths::app_socket`] (`app/app.sock` in the state
//!   directory), for approval requests only. It isn't the yo API: no API
//!   call asks or answers one.
//! - **Who it trusts:** before sending anything, the hook checks the
//!   socket is private (the user's, `0600` or tighter, in a directory only
//!   they can enter: [`crate::sock::check_socket`]) and that the process at
//!   its other end, as the system has it, runs the `yo-app` in the `yo.app`
//!   beside this `yo` ([`app_exe`]). Failing either, it asks nothing.
//! - **The wait:** one line of JSON each way, an [`Ask`] and its
//!   [`Answer`], waited for at most [`WAIT`], under the harness's hook
//!   timeout ([`HOOK_TIMEOUT_SECS`]). No app, a check that fails, the
//!   connection closing (the app withdrew it, or quit), the wait running
//!   out, or an answer that isn't for this request: no decision, and the
//!   harness's own prompt stands.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use yo_proto::approval::{Answer, Ask};

use crate::paths::Paths;
use crate::sock::check_socket;
use crate::sys::{AppConn, Sys};

/// The hook's timeout yo gives the harness for its `PermissionRequest`
/// hook: Claude's and Codex's default.
pub const HOOK_TIMEOUT_SECS: u64 = 600;

/// How long the hook waits on the app: under [`HOOK_TIMEOUT_SECS`], so it
/// returns before the harness gives up on it.
pub const WAIT: Duration = Duration::from_secs(HOOK_TIMEOUT_SECS - 30);

/// The app beside the `yo` at `yo` (links resolved): `DIR/yo.app/Contents/
/// MacOS/yo-app` for `DIR/yo`, as `yo app` opens it.
pub fn app_exe(yo: &Path) -> Option<PathBuf> {
    let yo = fs::canonicalize(yo).unwrap_or_else(|_| yo.to_path_buf());
    Some(yo.parent()?.join("yo.app/Contents/MacOS/yo-app"))
}

/// Why the app wasn't asked, or gave no answer.
#[derive(Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// No app runs: nothing to say.
    NoApp,
    /// Something's wrong, worth saying.
    Failed(String),
}

/// A connection to the app, checked as the module says.
fn open(sys: &dyn Sys, paths: &Paths) -> Result<Box<dyn AppConn>, NoAnswer> {
    let sock = paths.app_socket();
    if fs::symlink_metadata(&sock).is_err() {
        return Err(NoAnswer::NoApp);
    }
    let dir = sock.parent().unwrap_or(Path::new("/"));
    check_socket(&sock, dir).map_err(NoAnswer::Failed)?;
    let conn = sys.connect_app(&sock).map_err(|e| match e.kind() {
        // A socket left by an app that's gone.
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound => NoAnswer::NoApp,
        _ => NoAnswer::Failed(format!("{}: {e}", sock.display())),
    })?;
    let pid = conn
        .peer_pid()
        .map_err(|e| NoAnswer::Failed(format!("{}: no peer: {e}", sock.display())))?;
    let want =
        app_exe(&sys.exe()).ok_or_else(|| NoAnswer::Failed("no app beside this yo".into()))?;
    let real = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p);
    let got = sys.procs().exe(pid).map(real);
    if got.as_deref() != Some(real(want.clone()).as_path()) {
        return Err(NoAnswer::Failed(format!(
            "{} is held by process {pid} ({}), not {}",
            sock.display(),
            got.map_or_else(|| "unknown".into(), |g| g.display().to_string()),
            want.display()
        )));
    }
    Ok(conn)
}

/// Whether the app runs: its socket answers, and is the app's. Nothing
/// is sent. While it does, yo's hook leaves notifying to it.
pub fn app_runs(sys: &dyn Sys, paths: &Paths) -> bool {
    open(sys, paths).is_ok()
}

/// Asks the app about `ask`, waiting at most `wait`: whether it allowed it.
pub fn ask(sys: &dyn Sys, paths: &Paths, ask: &Ask, wait: Duration) -> Result<bool, NoAnswer> {
    let mut conn = open(sys, paths)?;
    let line = serde_json::to_string(ask).map_err(|e| NoAnswer::Failed(e.to_string()))?;
    let failed = |e: io::Error| NoAnswer::Failed(format!("the app: {e}"));
    conn.send_line(&line).map_err(failed)?;
    let Some(reply) = conn.recv_line(wait).map_err(failed)? else {
        return Err(NoAnswer::Failed("the app didn't answer in time".into()));
    };
    match serde_json::from_str::<Answer>(&reply) {
        Ok(a) if a.id == ask.id => Ok(a.allow),
        _ => Err(NoAnswer::Failed(format!(
            "the app's answer isn't one: {reply:.80}"
        ))),
    }
}

/// What the hook prints for the app's answer: the decision, as Claude and
/// Codex both read it from a `PermissionRequest` hook.
pub fn decision(allow: bool) -> String {
    let decision = if allow {
        serde_json::json!({ "behavior": "allow" })
    } else {
        serde_json::json!({ "behavior": "deny", "message": "Denied in yo's app." })
    };
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision,
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests;
