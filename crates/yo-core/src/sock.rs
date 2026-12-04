//! Checking a Unix socket is private before yo connects to it: yo's Codex
//! app-server's, and the app's (see "Approvals" in the design).

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

/// Checks `link` (a socket, or a link to one, as Codex leaves its own) leads to a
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
