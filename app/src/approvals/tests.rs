//! The desk, with a socket pair standing in for each hook's connection.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use serde_json::json;
use yo_proto::Listing;

use super::*;

fn ask(id: &str, key: &str) -> Ask {
    Ask {
        id: id.into(),
        key: key.into(),
        name: Some("feat".into()),
        harness: "claude".into(),
        tool: "Bash".into(),
        input: r#"{"command": "rm -rf build"}"#.into(),
        cwd: "/w".into(),
        shown_elsewhere: true,
    }
}

/// A hook sending `a`: its end of the connection, and the desk's.
fn hook(a: &Ask) -> (UnixStream, UnixStream) {
    let (mut hook, desk) = UnixStream::pair().unwrap();
    let mut line = serde_json::to_vec(a).unwrap();
    line.push(b'\n');
    hook.write_all(&line).unwrap();
    (hook, desk)
}

/// What the hook reads: its answer, or nothing (`""`) when it's closed.
fn heard(hook: &UnixStream) -> String {
    // macOS refuses a timeout on a socket whose other end has closed.
    let _ = hook.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    BufReader::new(hook).read_line(&mut line).unwrap();
    line
}

/// A look listing session `key` in `state`.
fn look(key: &str, state: &str) -> Look {
    let session = json!({
        "key": key, "state": state, "stateWords": state, "harness": "claude",
        "runner": "iterm", "worktree": "/w",
    });
    let listing: Listing = serde_json::from_value(json!({
        "rows": [session], "records": 1, "repos": [], "harnesses": [], "now": 0,
    }))
    .unwrap();
    Look {
        listing: Some(listing),
        error: None,
    }
}

#[test]
fn a_request_is_held_until_answered_once() {
    let desk = Desk::default();
    let at = Instant::now();
    let (h1, d1) = hook(&ask("r1", "k1"));
    let (h2, d2) = hook(&ask("r2", "k2"));
    assert_eq!(desk.take(d1, at).unwrap(), ask("r1", "k1"));
    desk.take(d2, at).unwrap();
    assert_eq!(desk.list(), [ask("r1", "k1"), ask("r2", "k2")]);

    desk.answer("r2", false).unwrap();
    assert_eq!(heard(&h2), "{\"id\":\"r2\",\"allow\":false}\n");
    desk.answer("r1", true).unwrap();
    assert_eq!(heard(&h1), "{\"id\":\"r1\",\"allow\":true}\n");
    assert!(desk.list().is_empty());
    // Once.
    assert!(desk.answer("r1", false).is_err());
}

#[test]
fn what_isn_t_a_request_isn_t_held() {
    let desk = Desk::default();
    let (mut h, d) = UnixStream::pair().unwrap();
    h.write_all(b"allow everything\n").unwrap();
    assert!(desk.take(d, Instant::now()).is_err());
    // The same id twice: the second is refused.
    let (_h1, d1) = hook(&ask("r1", "k1"));
    let (_h2, d2) = hook(&ask("r1", "k2"));
    desk.take(d1, Instant::now()).unwrap();
    assert!(desk.take(d2, Instant::now()).is_err());
    assert_eq!(desk.list(), [ask("r1", "k1")]);
}

#[test]
fn a_request_no_longer_waiting_is_withdrawn_and_its_hook_ended() {
    let desk = Desk::default();
    let at = Instant::now();
    let (h, d) = hook(&ask("r1", "k1"));
    desk.take(d, at).unwrap();

    // Too soon to tell, or nothing to tell by: kept.
    assert!(!desk.looked(&look("k1", "idle"), at));
    assert!(!desk.looked(&Look::default(), at + GRACE));
    // Still needing you: kept.
    assert!(!desk.looked(&look("k1", "needs-you"), at + GRACE));
    assert!(!desk.looked(&look("k1", "waiting?"), at + GRACE));
    // Answered in the terminal: withdrawn, and the hook's connection
    // closed, so it ends with no decision.
    assert!(desk.looked(&look("k1", "working"), at + GRACE));
    assert!(desk.list().is_empty());
    assert_eq!(heard(&h), "");

    // A session that's gone.
    let (_h, d) = hook(&ask("r2", "k2"));
    desk.take(d, at).unwrap();
    assert!(desk.looked(&look("k1", "needs-you"), at + GRACE));

    // A harness that shows its prompt nowhere else while the hook waits
    // (Codex): its status says nothing, and only its session going, or
    // its hook, ends it.
    let (_h, d) = hook(&Ask {
        shown_elsewhere: false,
        ..ask("r5", "k1")
    });
    desk.take(d, at).unwrap();
    assert!(!desk.looked(&look("k1", "working"), at + GRACE));
    assert!(desk.looked(&look("k9", "needs-you"), at + GRACE));
    assert!(desk.list().is_empty());

    // Held too long.
    let (_h, d) = hook(&ask("r3", "k1"));
    desk.take(d, at).unwrap();
    assert!(desk.looked(&look("k1", "needs-you"), at + HELD));

    // Its hook gave up.
    let (h, d) = hook(&ask("r4", "k1"));
    desk.take(d, at).unwrap();
    drop(h);
    assert!(desk.looked(&look("k1", "needs-you"), at));
    assert!(desk.list().is_empty());
}

/// A needs-you note for session `key`.
fn note(key: &str) -> Note {
    Note {
        key: key.into(),
        title: format!("yo: {key} needs you"),
        body: "needs you".into(),
    }
}

#[test]
fn a_session_with_a_request_held_gets_no_needs_you_notification() {
    let desk = Desk::default();
    let (_h, d) = hook(&ask("r1", "k1"));
    desk.take(d, Instant::now()).unwrap();
    // Its request's notification said so already; another's still shows.
    assert_eq!(desk.unheld(vec![note("k1"), note("k2")]), [note("k2")]);
    // Answered, it's notified again when it next comes to need you.
    desk.answer("r1", true).unwrap();
    assert_eq!(desk.unheld(vec![note("k1")]), [note("k1")]);
}

#[test]
fn a_requests_notification_follows_yos_notify_setting() {
    let shown = Some((
        "yo: feat asks to use Bash".to_string(),
        "Allow or deny it in yo's window.".to_string(),
    ));
    let mut on = look("k1", "needs-you");
    on.listing.as_mut().unwrap().notify = true;
    assert_eq!(ask_note(&ask("r1", "k1"), &on), shown);
    // Off: none.
    assert_eq!(ask_note(&ask("r1", "k1"), &look("k1", "needs-you")), None);
    // Before the first look, or with a look that failed: on.
    assert_eq!(ask_note(&ask("r1", "k1"), &Look::default()), shown);
    // Unnamed, by its key.
    let unnamed = Ask {
        name: None,
        ..ask("r1", "k1")
    };
    assert_eq!(
        ask_note(&unnamed, &on).unwrap().0,
        "yo: k1 asks to use Bash"
    );
}
