use std::fs;
use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::events::hook;
use crate::fake::{FakeSys, TempDir};
use crate::ledger::{Entry, Key, Record};

/// 2026-11-29T12:00:00Z
const NOW: u64 = 1_795_953_600;
const TX: &str = "22e1ea3b-69ef-4a70-bd22-e3f66662d8e0";
const RX: &str = "e67baeb8-3090-49e6-a4fa-f7d4a512ccf5";
const SENT: &str = include_str!("../harness/claude/fixtures/sent.json");
const RECEIVED: &str = include_str!("../harness/claude/fixtures/received.json");
const TEXT_SENT: &str = "Line one of the spike. Line two: PONG please.";

/// A sandbox whose ledger has `spike-tx` (session `TX`) and `rx` (session
/// `RX`, started by `spike-tx`, and renamed `spike-rx` in Claude since), and
/// a third, `other` (session `o1`).
fn sandbox() -> (TempDir, Arc<FakeSys>, Ctx) {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    sys.set_now(NOW);
    let ctx = Ctx::load(sys.clone(), t.path()).unwrap();
    for (key, name, id, from) in [
        ("k-tx", "spike-tx", TX, None),
        ("k-rx", "rx", RX, Some("spike-tx")),
        ("k-other", "other", "o1", None),
    ] {
        let mut e = Entry {
            key: Key(key.into()),
            record: Record {
                worktree: t.path().join(name),
                session_id: Some(id.into()),
                name: Some(name.into()),
                from: from.map(str::to_string),
                ..Record::default()
            },
        };
        ctx.ledger().write(&mut e).unwrap();
    }
    (t, sys, ctx)
}

/// A hook run in the session whose ledger key is `key`.
fn hook_in(sys: &Arc<FakeSys>, key: &str, payload: &str) {
    sys.set_env("YO_SESSION_KEY", key);
    hook(sys.clone(), None, payload);
}

/// `payload` with `field` set to `v`.
fn with(payload: &str, field: &str, v: Value) -> String {
    let mut p: Value = serde_json::from_str(payload).unwrap();
    p[field] = v;
    p.to_string()
}

fn brief(list: &[Message]) -> Vec<(Option<&str>, &str, State, &str)> {
    list.iter()
        .map(|m| (m.from.as_deref(), m.to.as_str(), m.state, m.text.as_str()))
        .collect()
}

#[test]
fn both_ends_logged_is_one_confirmed_message() {
    let (_t, sys, ctx) = sandbox();
    // The receiver's hook can run before the sender's.
    hook_in(&sys, "k-rx", RECEIVED);
    sys.set_now(NOW + 1);
    hook_in(&sys, "k-tx", SENT);
    let got = timeline(&ctx);
    assert_eq!(
        brief(&got),
        [(Some("spike-tx"), "spike-rx", State::Confirmed, TEXT_SENT)]
    );
    assert_eq!(got[0].via, Via::Peer);
    assert_eq!(got[0].ts, (NOW as i64 + 1) * 1000);
    assert_eq!(got[0].from_session.as_deref(), Some(TX));
    assert_eq!(got[0].to_session.as_deref(), Some(RX));
}

#[test]
fn a_typed_envelope_is_only_claimed() {
    let (_t, sys, ctx) = sandbox();
    // Typed into rx, naming tx, which sent nothing.
    hook_in(&sys, "k-rx", RECEIVED);
    // tx's send of other text, or to someone else, or long before, doesn't
    // confirm it either.
    let other_text = with(
        SENT,
        "tool_input",
        json!({"to": "rx", "message": "something else"}),
    );
    hook_in(&sys, "k-tx", &other_text);
    let to_other = with(
        SENT,
        "tool_input",
        json!({"to": "other", "message": TEXT_SENT}),
    );
    hook_in(&sys, "k-tx", &to_other);
    sys.set_now(NOW + 3600);
    hook_in(&sys, "k-tx", SENT);
    // The same send from another session isn't its sender's.
    sys.set_now(NOW);
    hook_in(&sys, "k-other", &with(SENT, "session_id", json!("o1")));
    let got = timeline(&ctx);
    assert_eq!(got[0].state, State::Claimed);
    assert_eq!(got[0].from.as_deref(), Some("spike-tx"));
    assert_eq!(got[0].from_session, None);
    assert!(got[1..].iter().all(|m| m.state == State::Sent), "{got:?}");
}

#[test]
fn a_typed_envelope_naming_a_real_sender_is_only_claimed() {
    let (_t, sys, ctx) = sandbox();
    // tx really sends once; rx also gets the same text typed, claiming tx:
    // one send confirms one receipt, never two.
    let claims_tx = with(
        RECEIVED,
        "prompt",
        json!(format!(
            "<cross-session-message from-name=\"spike-tx\">\n{TEXT_SENT}\n</cross-session-message>"
        )),
    );
    hook_in(&sys, "k-rx", &claims_tx);
    sys.set_now(NOW + 1);
    hook_in(&sys, "k-tx", SENT);
    sys.set_now(NOW + 2);
    hook_in(&sys, "k-rx", &claims_tx);
    let got = timeline(&ctx);
    let states: Vec<State> = got.iter().map(|m| m.state).collect();
    assert_eq!(states, [State::Confirmed, State::Claimed]);
}

#[test]
fn with_event_text_off_nothing_is_confirmed() {
    let (t, sys, ctx) = sandbox();
    let cfg = t.path().join("c.json");
    fs::write(&cfg, r#"{"defaults": {"eventText": false}}"#).unwrap();
    sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
    hook_in(&sys, "k-rx", RECEIVED);
    hook_in(&sys, "k-tx", SENT);
    let got = timeline(&ctx);
    assert_eq!(
        brief(&got),
        [
            (Some("spike-tx"), "spike-rx", State::Claimed, ""),
            (Some("spike-tx"), "spike-rx", State::Sent, ""),
        ]
    );
}

#[test]
fn yo_s_own_sends_are_logged_and_a_relayed_one_is_confirmed() {
    let (_t, sys, ctx) = sandbox();
    // From a shell, through the relay, to rx: rx hears it from yo-relay.
    crate::events::delivered(&ctx, "rx", Via::Relay, "status?");
    let from_relay = with(
        RECEIVED,
        "prompt",
        json!(
            "<cross-session-message from=\"uds:/x\" from-name=\"yo-relay\">\nstatus?\n</cross-session-message>"
        ),
    );
    hook_in(&sys, "k-rx", &from_relay);
    // From inside tx, typed into a Codex session, which logs nothing of it.
    sys.set_env("CLAUDE_CODE_SESSION_ID", TX);
    sys.set_now(NOW + 5);
    crate::events::delivered(&ctx, "cx", Via::Typed, "done: PR #9");
    let got = timeline(&ctx);
    assert_eq!(
        brief(&got),
        [
            (None, "spike-rx", State::Confirmed, "status?"),
            (Some("spike-tx"), "cx", State::Sent, "done: PR #9"),
        ]
    );
    assert_eq!(got[0].via, Via::Relay);
    assert_eq!(got[1].via, Via::Typed);
}

#[test]
fn a_send_that_failed_is_not_sent() {
    let (_t, sys, ctx) = sandbox();
    hook_in(
        &sys,
        "k-tx",
        include_str!("../harness/claude/fixtures/failed.json"),
    );
    assert_eq!(
        brief(&timeline(&ctx)),
        [(Some("spike-tx"), "spike-nobody", State::NotSent, "hi")]
    );
}

#[test]
fn listed_by_session_or_by_the_sessions_one_started() {
    let (_t, sys, ctx) = sandbox();
    let send = |key: &str, id: &str, to: &str, text: &str| {
        let p = with(SENT, "tool_input", json!({"to": to, "message": text}));
        hook_in(&sys, key, &with(&p, "session_id", json!(id)));
    };
    send("k-tx", TX, "rx", "a");
    send("k-rx", RX, "x", "b");
    send("k-other", "o1", "y", "c");
    let texts =
        |sel: Select| -> Vec<String> { list(&ctx, &sel).into_iter().map(|m| m.text).collect() };
    assert_eq!(texts(Select::default()), ["a", "b", "c"]);
    let of = |s: &str| Select {
        session: Some(s.into()),
        ..Select::default()
    };
    assert_eq!(texts(of("rx")), ["a", "b"]);
    // By its id too.
    assert_eq!(texts(of(RX)), ["a", "b"]);
    assert_eq!(texts(of("nobody")), Vec::<String>::new());
    // spike-tx started rx: their messages, not other's.
    let from = Select {
        from: Some("spike-tx".into()),
        ..Select::default()
    };
    assert_eq!(texts(from), ["a", "b"]);
}
