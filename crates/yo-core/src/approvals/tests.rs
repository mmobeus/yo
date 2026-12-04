//! Asking the app, against the fake `Sys` (its fake app, and the process
//! at the socket's other end) and a real socket under a temporary state
//! directory, which the checks look at.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::Duration;

use super::*;
use crate::fake::{FakeSys, TempDir};

/// The app's pid, in these tests.
const APP: u32 = 80;

fn the_ask() -> Ask {
    Ask {
        id: "r1".into(),
        key: "dev/yo-worktrees/feat".into(),
        name: Some("feat".into()),
        harness: "claude".into(),
        tool: "Bash".into(),
        input: r#"{"command": "rm -rf build"}"#.into(),
        cwd: "/w".into(),
        shown_elsewhere: true,
    }
}

/// A state directory under `t` (kept short: a socket's path is limited),
/// with the app's socket made as the app makes it. Keep the listener.
fn sandbox(t: &Path) -> (FakeSys, Paths, UnixListener) {
    let sys = FakeSys::new(t);
    sys.set_env("XDG_STATE_HOME", &t.join("s").to_string_lossy());
    let paths = Paths::new(&sys);
    let sock = paths.app_socket();
    let dir = sock.parent().unwrap();
    fs::create_dir_all(dir).unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    let l = UnixListener::bind(&sock).unwrap();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    (sys, paths, l)
}

/// The app runs as process [`APP`], the `yo-app` beside the fake's yo,
/// answering each request with `reply`.
fn app(sys: &FakeSys, paths: &Paths, reply: Option<&str>) {
    sys.add_process(APP, "yo-app", None);
    sys.set_exe(APP, &app_exe(&sys.exe()).unwrap());
    sys.app_listen(&paths.app_socket(), APP, reply);
}

#[test]
fn the_app_is_beside_yo() {
    assert_eq!(
        app_exe(Path::new("/opt/yo/bin/yo")).unwrap(),
        Path::new("/opt/yo/bin/yo.app/Contents/MacOS/yo-app")
    );
}

#[test]
fn the_app_s_answer_is_the_decision() {
    let t = TempDir::new().unwrap();
    let (sys, paths, _l) = sandbox(t.path());
    app(&sys, &paths, Some(r#"{"id":"{id}","allow":true}"#));
    assert!(app_runs(&sys, &paths));
    assert_eq!(ask(&sys, &paths, &the_ask(), WAIT), Ok(true));
    // What was sent is the request, whole.
    let got: Ask = serde_json::from_str(sys.app_got().last().unwrap()).unwrap();
    assert_eq!(got, the_ask());

    app(&sys, &paths, Some(r#"{"id":"{id}","allow":false}"#));
    assert_eq!(ask(&sys, &paths, &the_ask(), WAIT), Ok(false));
}

#[test]
fn with_no_app_nothing_is_asked() {
    let t = TempDir::new().unwrap();
    let (sys, paths, l) = sandbox(t.path());
    // A socket left behind, with nothing listening.
    assert!(!app_runs(&sys, &paths));
    assert_eq!(ask(&sys, &paths, &the_ask(), WAIT), Err(NoAnswer::NoApp));
    // No socket at all.
    drop(l);
    fs::remove_file(paths.app_socket()).unwrap();
    assert_eq!(ask(&sys, &paths, &the_ask(), WAIT), Err(NoAnswer::NoApp));
    assert!(sys.app_got().is_empty());
}

#[test]
fn only_the_app_beside_this_yo_is_asked() {
    let t = TempDir::new().unwrap();
    let (sys, paths, _l) = sandbox(t.path());
    // Something else holds the socket: another program, or another yo's app.
    // A path that's nowhere, so no system resolves it to another (Linux's
    // /usr/bin/python3 is a link).
    sys.add_process(APP, "python3", None);
    sys.set_exe(APP, Path::new("/opt/other/python3"));
    sys.app_listen(
        &paths.app_socket(),
        APP,
        Some(r#"{"id":"{id}","allow":true}"#),
    );
    let Err(NoAnswer::Failed(why)) = ask(&sys, &paths, &the_ask(), WAIT) else {
        panic!("asked another program");
    };
    assert!(
        why.contains("is held by process 80 (/opt/other/python3)"),
        "{why}"
    );
    sys.set_exe(APP, Path::new("/other/yo.app/Contents/MacOS/yo-app"));
    assert!(ask(&sys, &paths, &the_ask(), WAIT).is_err());
    // A process that's gone.
    sys.app_listen(
        &paths.app_socket(),
        81,
        Some(r#"{"id":"{id}","allow":true}"#),
    );
    assert!(ask(&sys, &paths, &the_ask(), WAIT).is_err());
    assert!(!app_runs(&sys, &paths));
    assert!(sys.app_got().is_empty(), "nothing is sent to a stranger");
}

#[test]
fn a_socket_open_to_others_is_not_used() {
    let t = TempDir::new().unwrap();
    let (sys, paths, _l) = sandbox(t.path());
    app(&sys, &paths, Some(r#"{"id":"{id}","allow":true}"#));
    let sock = paths.app_socket();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(matches!(
        ask(&sys, &paths, &the_ask(), WAIT),
        Err(NoAnswer::Failed(_))
    ));
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(sock.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(ask(&sys, &paths, &the_ask(), WAIT).is_err());
    assert!(sys.app_got().is_empty());
}

#[test]
fn anything_but_an_answer_to_this_request_is_none() {
    let t = TempDir::new().unwrap();
    let (sys, paths, _l) = sandbox(t.path());
    for reply in [
        r#"{"id":"another","allow":true}"#,
        r#"{"id":"{id}","allow":"yes"}"#,
        r#"{"id":"{id}"}"#,
        "allow",
    ] {
        app(&sys, &paths, Some(reply));
        assert!(
            matches!(
                ask(&sys, &paths, &the_ask(), WAIT),
                Err(NoAnswer::Failed(_))
            ),
            "{reply}"
        );
    }
    // No answer in time.
    app(&sys, &paths, None);
    let Err(NoAnswer::Failed(why)) = ask(&sys, &paths, &the_ask(), Duration::from_millis(1)) else {
        panic!("an answer from nowhere");
    };
    assert_eq!(why, "the app didn't answer in time");
}

#[test]
fn the_wait_ends_before_the_harness_gives_up() {
    assert!(WAIT < Duration::from_secs(HOOK_TIMEOUT_SECS));
}

#[test]
fn the_decision_is_what_claude_and_codex_read() {
    let v: serde_json::Value = serde_json::from_str(&decision(true)).unwrap();
    assert_eq!(
        v,
        serde_json::json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}}})
    );
    let v: serde_json::Value = serde_json::from_str(&decision(false)).unwrap();
    assert_eq!(v["hookSpecificOutput"]["decision"]["behavior"], "deny");
}
