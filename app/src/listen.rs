//! The app's socket, `<state>/app/app.sock`: while the app listens on it,
//! yo's hook leaves notifying to the app (`yo_core::approvals::app_runs`).
//! Phase 6's approvals take it over for their requests; for now each
//! connection is accepted and closed.

use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use yo_proto::paths::{app_socket, state_dir};

#[cfg(test)]
mod tests;

/// yo's state directory, as the `yo` beside the app has it, from the
/// environment `yo app` started the app with.
pub fn state() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let xdg = std::env::var("XDG_STATE_HOME").ok();
    Some(state_dir(xdg.as_deref(), Path::new(&home)))
}

/// Listens on the app's socket in `state`: its directory made (`0700`,
/// tightened if it's looser), a stale socket from an app that's gone
/// removed, and the socket `0600`. Refused while another app listens on
/// it, and when something that isn't a socket is in its place.
pub fn bind(state: &Path) -> io::Result<UnixListener> {
    let sock = app_socket(state);
    let dir = sock.parent().unwrap_or(state);
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    match fs::symlink_metadata(&sock) {
        Ok(m) if !m.file_type().is_socket() => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} isn't a socket", sock.display()),
            ));
        }
        Ok(_) if UnixStream::connect(&sock).is_ok() => {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another yo app listens on {}", sock.display()),
            ));
        }
        Ok(_) => fs::remove_file(&sock)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&sock)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Accepts each connection and closes it, on a thread of its own, for as
/// long as the app runs.
pub fn serve(listener: UnixListener) {
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            drop(conn);
        }
    });
}
