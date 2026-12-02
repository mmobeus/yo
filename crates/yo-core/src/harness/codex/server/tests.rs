//! yo's Codex server, against the fake `Sys` (its fake app-server) and
//! real files under a temporary `HOME`: a real socket, which the checks
//! look at, and the fake listening on its path.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::fake::{FakeSys, TempDir};

/// Codex's socket for `f`, as it leaves one: `f.sock` a link to a socket
/// in a `0700` directory of the user's (here `HOME/d/s`, kept short).
pub(crate) fn codex_socket(home: &Path, f: &Files) -> (PathBuf, UnixListener) {
    let d = home.join("d");
    fs::create_dir_all(&d).unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o700)).unwrap();
    let sock = d.join("s");
    let _ = fs::remove_file(&sock);
    let l = UnixListener::bind(&sock).unwrap();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    fs::create_dir_all(&f.dir).unwrap();
    fs::set_permissions(&f.dir, fs::Permissions::from_mode(0o700)).unwrap();
    let _ = fs::remove_file(&f.sock);
    symlink(&sock, &f.sock).unwrap();
    (sock, l)
}

/// yo's server running (pid 70) on Codex `version`, as `codex` reports
/// `version` too, with the fake app-server listening. Keep the listener.
pub(crate) fn running(sys: &FakeSys, home: &Path, version: &str) -> UnixListener {
    let f = Files::new(sys);
    let (sock, l) = codex_socket(home, &f);
    fs::write(&f.about, r#"{"pid":70,"program":"codex"}"#).unwrap();
    sys.add_process(70, "codex", None);
    sys.set_command(
        70,
        &format!("codex app-server --listen unix://{}", f.sock.display()),
    );
    sys.listen(&sock);
    sys.reply(
        "initialize",
        json!({"userAgent": format!("yo/{version} (Mac OS 27.0.0; arm64)"), "codexHome": "/h/.codex"}),
    );
    sys.reply(
        "thread/loaded/list",
        json!({"data": [], "nextCursor": null}),
    );
    sys.answer_ok(
        "sh",
        &["-c", "codex --version"],
        &format!("codex-cli {version}\n"),
    );
    l
}

#[test]
fn its_socket_must_be_the_users_alone() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let f = Files::new(&sys);
    let (sock, _l) = codex_socket(t.path(), &f);
    assert_eq!(check_socket(&f.sock, &f.dir), Ok(sock.clone()));
    // A socket yo listens on directly is fine too.
    assert_eq!(check_socket(&sock, &f.dir), Ok(sock.clone()));

    // Open to others: the socket, or its directory.
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o666)).unwrap();
    let e = check_socket(&f.sock, &f.dir).unwrap_err();
    assert!(e.contains("is open to others (mode 666"), "{e}");
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    let d = sock.parent().unwrap();
    fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
    let e = check_socket(&f.sock, &f.dir).unwrap_err();
    assert!(e.contains("is open to others (mode 755"), "{e}");
    fs::set_permissions(d, fs::Permissions::from_mode(0o700)).unwrap();

    // Not a socket, or not there.
    let file = d.join("f");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(&f.sock).unwrap();
    symlink(&file, &f.sock).unwrap();
    let e = check_socket(&f.sock, &f.dir).unwrap_err();
    assert!(e.ends_with("isn't a socket"), "{e}");
    fs::remove_file(&f.sock).unwrap();
    symlink(d.join("gone"), &f.sock).unwrap();
    assert!(check_socket(&f.sock, &f.dir).is_err());
    fs::remove_file(&f.sock).unwrap();
    assert!(check_socket(&f.sock, &f.dir).is_err());
}

#[test]
fn a_running_server_of_the_same_version_is_used() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let _l = running(&sys, t.path(), "0.172.0");
    assert_eq!(server_pid(&sys), Some(70));
    let mut notes = Vec::new();
    let c = connect(&sys, "codex", &mut notes).unwrap();
    assert_eq!(c.version.as_deref(), Some("0.172.0"));
    assert!(notes.is_empty(), "{notes:?}");
    assert!(sys.spawned().is_empty());
    assert!(sys.signals().is_empty());
    // Opened as the protocol has it: initialize, then initialized.
    let sent = sys.sent();
    assert_eq!(sent[0]["method"], "initialize");
    assert_eq!(sent[0]["params"]["capabilities"]["experimentalApi"], true);
    assert_eq!(sent[1], json!({"method": "initialized"}));
}

#[test]
fn a_loosened_socket_is_refused() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let _l = running(&sys, t.path(), "0.172.0");
    let sock = t.path().join("d/s");
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o660)).unwrap();
    let e = connect(&sys, "codex", &mut Vec::new()).err().unwrap();
    assert!(
        e.to_string()
            .starts_with("refusing yo's Codex server's socket:"),
        "{e}"
    );
    // Nothing was sent.
    assert!(sys.sent().is_empty());
}

#[test]
fn an_older_one_is_restarted_only_when_idle() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let _l = running(&sys, t.path(), "0.171.0");
    sys.answer_ok("sh", &["-c", "codex --version"], "codex-cli 0.172.0\n");
    // A thread loaded: used as it is.
    sys.reply(
        "thread/loaded/list",
        json!({"data": ["01a23451-f5c0-70c3-9fa8-f40b2e9221b4"]}),
    );
    let mut notes = Vec::new();
    connect(&sys, "codex", &mut notes).unwrap();
    assert_eq!(
        notes,
        [
            "yo's Codex server needs a restart (it's 0.171.0, and codex is 0.172.0), but it has sessions loaded: it restarts once they've gone idle"
        ]
    );
    assert!(sys.signals().is_empty());

    // None loaded: ended, and another started (which, in the fake, never
    // listens).
    sys.reply("thread/loaded/list", json!({"data": []}));
    let e = connect(&sys, "codex", &mut Vec::new()).err().unwrap();
    assert!(
        e.to_string().starts_with("yo's Codex server didn't start"),
        "{e}"
    );
    assert_eq!(sys.signals(), [(70, Signal::Term)]);
    let spawned = sys.spawned();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].program, "sh");
    assert!(spawned[0].args[1].contains(" codex app-server --listen "));
}

#[test]
fn another_command_is_restarted_too() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let _l = running(&sys, t.path(), "0.172.0");
    sys.answer_ok(
        "sh",
        &["-c", "CODEX_HOME=/c codex --version"],
        "codex-cli 0.172.0\n",
    );
    // While it has a thread loaded, it's refused: another Codex home's
    // account and config aren't this session's to use.
    sys.reply("thread/loaded/list", json!({"data": ["t"]}));
    let e = connect(&sys, "CODEX_HOME=/c codex", &mut Vec::new())
        .err()
        .unwrap();
    assert!(
        e.to_string().starts_with(
            "yo's Codex server runs codex, not CODEX_HOME=/c codex, and has sessions loaded"
        ),
        "{e}"
    );
    assert!(sys.signals().is_empty());
    // Idle: restarted with it.
    sys.reply("thread/loaded/list", json!({"data": []}));
    let e = connect(&sys, "CODEX_HOME=/c codex", &mut Vec::new())
        .err()
        .unwrap();
    assert!(
        e.to_string().starts_with("yo's Codex server didn't start"),
        "{e}"
    );
    assert_eq!(sys.signals(), [(70, Signal::Term)]);
}

#[test]
fn it_starts_with_the_logins_variables_only() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    for (k, v) in [
        ("HOME", "/h"),
        ("PATH", "/bin:/usr/bin"),
        ("CODEX_HOME", "/h/.codex"),
        ("YO_SESSION_KEY", "k"),
        ("ITERM_SESSION_ID", "w0t0p0:x"),
        ("CODEX_THREAD_ID", "t"),
        ("CLAUDECODE", "1"),
    ] {
        sys.set_env(k, v);
    }
    let f = Files::new(&sys);
    let line = start_line(&sys, &f, "codex");
    let pid = f.dir.join("server.pid");
    assert_eq!(
        line,
        format!(
            "echo $$ > {}; exec env -i CODEX_HOME=/h/.codex HOME=/h PATH=/bin:/usr/bin codex app-server --listen unix://{} > {} 2>&1",
            pid.display(),
            f.sock.display(),
            f.log.display()
        )
    );
}

#[test]
fn versions_as_codex_says_them() {
    assert_eq!(
        cli_version("codex-cli 0.172.0\n").as_deref(),
        Some("0.172.0")
    );
    assert_eq!(cli_version("oops"), None);
    assert_eq!(
        agent_version("yo/0.172.0 (Mac OS 27.0.0; arm64) iTerm.app/3.7.9").as_deref(),
        Some("0.172.0")
    );
    assert_eq!(agent_version("yo"), None);
}

#[test]
fn its_files_are_private() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let f = Files::new(&sys);
    fs::create_dir_all(&f.dir).unwrap();
    fs::set_permissions(&f.dir, fs::Permissions::from_mode(0o755)).unwrap();
    make_dir(&f.dir).unwrap();
    let mode = fs::metadata(&f.dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}
