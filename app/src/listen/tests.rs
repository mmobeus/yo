use std::os::unix::fs::PermissionsExt;

use super::*;

/// A directory of its own under the system's temporary one, removed when
/// dropped. Short, since a socket's path is limited to about 100 bytes.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = PathBuf::from("/tmp").join(format!("yo-app-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(p: &Path) -> u32 {
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn it_listens_in_a_private_directory_and_takes_over_a_stale_socket() {
    let state = Scratch::new("bind");
    let sock = state.0.join("app/app.sock");
    // A directory left looser is tightened.
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    fs::set_permissions(sock.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
    let first = bind(&sock).unwrap();
    assert_eq!(mode(sock.parent().unwrap()), 0o700);
    assert_eq!(mode(&sock), 0o600);
    assert!(UnixStream::connect(&sock).is_ok());

    // Another app while this one listens: refused, and this one's kept.
    let again = bind(&sock).unwrap_err();
    assert_eq!(again.kind(), io::ErrorKind::AddrInUse);
    assert!(UnixStream::connect(&sock).is_ok());

    // Gone, its socket left behind: the next app takes it over.
    drop(first);
    assert!(UnixStream::connect(&sock).is_err());
    let next = bind(&sock).unwrap();
    serve(next);
    assert!(UnixStream::connect(&sock).is_ok());
}

#[test]
fn something_that_isnt_a_socket_is_left_alone() {
    let state = Scratch::new("file");
    let sock = state.0.join("app/app.sock");
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    fs::write(&sock, "mine").unwrap();
    assert_eq!(
        bind(&sock).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(&sock).unwrap(), "mine");
}
