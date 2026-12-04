//! The app's socket, `<state>/app/app.sock`, its path from `yo app`
//! (`YO_APP_SOCKET`, yo-core's `Paths::app_socket`): while the app listens
//! on it, yo's hook leaves notifying to the app
//! (`yo_core::approvals::app_runs`). Phase 6's approvals take it over for
//! their requests; for now each connection is accepted and closed.

use std::fs;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// Where to listen, as `yo app` said (`YO_APP_SOCKET`): `None` when the app
/// was opened some other way, and then it doesn't listen.
pub fn socket() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("YO_APP_SOCKET")?);
    path.is_absolute().then_some(path)
}

/// Listens on the app's socket `sock`: its directory made (`0700`,
/// tightened if it's looser), a stale socket from an app that's gone
/// removed, and the socket `0600`. Refused while another app listens on
/// it, and when something that isn't a socket is in its place.
pub fn bind(sock: &Path) -> io::Result<UnixListener> {
    let Some(dir) = sock.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no directory", sock.display()),
        ));
    };
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    match fs::symlink_metadata(sock) {
        Ok(m) if !m.file_type().is_socket() => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} isn't a socket", sock.display()),
            ));
        }
        Ok(_) if UnixStream::connect(sock).is_ok() => {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("another yo app listens on {}", sock.display()),
            ));
        }
        Ok(_) => fs::remove_file(sock)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(sock)?;
    fs::set_permissions(sock, fs::Permissions::from_mode(0o600))?;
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
