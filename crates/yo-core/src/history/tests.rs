use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::events::{Via, hook};
use crate::fake::{FakeSys, TempDir};
use crate::ledger::{Key, Record};

/// 2026-11-29T12:00:00Z
const NOW: u64 = 1_795_953_600;
const RX: &str = "e67baeb8-3090-49e6-a4fa-f7d4a512ccf5";
const RECEIVED: &str = include_str!("../harness/claude/fixtures/received.json");

/// A sandbox whose ledger has `rx` (session `RX`, started with a brief),
/// and `rx`'s entry.
fn sandbox() -> (TempDir, Arc<FakeSys>, Ctx, Entry) {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    sys.set_now(NOW);
    let ctx = Ctx::load(sys.clone(), t.path()).unwrap();
    let mut e = Entry {
        key: Key("k-rx".into()),
        record: Record {
            worktree: t.path().join("rx"),
            session_id: Some(RX.into()),
            name: Some("rx".into()),
            brief: Some("fix the build".into()),
            ..Record::default()
        },
    };
    ctx.ledger().write(&mut e).unwrap();
    (t, sys, ctx, e)
}

/// A prompt submitted in session `session`, run with `YO_SESSION_KEY` set
/// to `key`.
fn prompt(sys: &Arc<FakeSys>, key: &str, session: &str, text: &str) {
    let mut p: Value = serde_json::from_str(RECEIVED).unwrap();
    p["prompt"] = json!(text);
    p["session_id"] = json!(session);
    sys.set_env("YO_SESSION_KEY", key);
    hook(sys.clone(), None, &p.to_string());
}

/// Each thing said, as (what, text).
fn told(list: &[Said]) -> Vec<(&str, &str)> {
    list.iter()
        .map(|s| match s {
            Said::Prompt { text, brief, .. } => {
                (if *brief { "brief" } else { "prompt" }, text.as_str())
            }
            Said::Message(m) => ("message", m.text.as_str()),
        })
        .collect()
}

#[test]
fn its_brief_then_its_prompts_and_messages_in_order() {
    let (_t, sys, ctx, e) = sandbox();
    prompt(&sys, "k-rx", RX, "fix the build");
    sys.set_now(NOW + 60);
    prompt(&sys, "k-rx", RX, "and the docs");
    sys.set_now(NOW + 120);
    // A message from another session, in its envelope: a message, not a
    // prompt.
    hook(sys.clone(), None, RECEIVED);
    assert_eq!(
        told(&of(&ctx, &e).said),
        [
            ("brief", "fix the build"),
            ("prompt", "and the docs"),
            ("message", "Line one of the spike. Line two: PONG please."),
        ]
    );
}

#[test]
fn a_prompt_yo_delivered_is_shown_once_as_the_message() {
    let (_t, sys, ctx, e) = sandbox();
    prompt(&sys, "k-rx", RX, "fix the build");
    sys.set_now(NOW + 600);
    sys.set_env("YO_SESSION_KEY", "");
    crate::events::delivered(&ctx, "rx", Via::Typed, "status?");
    sys.set_now(NOW + 601);
    prompt(&sys, "k-rx", RX, "status?");
    let got = of(&ctx, &e).said;
    assert_eq!(
        told(&got),
        [("brief", "fix the build"), ("message", "status?")]
    );
    let Said::Message(m) = &got[1] else {
        unreachable!()
    };
    assert_eq!((m.from.as_deref(), m.via), (None, Via::Typed));
}

#[test]
fn another_sessions_prompts_and_a_session_started_inside_it_are_left_out() {
    let (_t, sys, ctx, e) = sandbox();
    prompt(&sys, "k-other", "o1", "not yours");
    // A `codex exec` inside rx inherits its key, not its id.
    prompt(&sys, "k-rx", "child", "nor this");
    prompt(&sys, "k-rx", RX, "fix the build");
    assert_eq!(told(&of(&ctx, &e).said), [("brief", "fix the build")]);
}

#[test]
fn before_it_has_an_id_its_prompts_are_found_by_its_key() {
    let (_t, sys, ctx, mut e) = sandbox();
    e.record.session_id = None;
    e.record.brief = None;
    ctx.ledger().write(&mut e).unwrap();
    prompt(&sys, "k-rx", "new", "hello");
    prompt(&sys, "k-other", "o1", "not yours");
    assert_eq!(told(&of(&ctx, &e).said), [("prompt", "hello")]);
}

#[test]
fn the_same_text_typed_again_later_is_a_prompt_of_its_own() {
    let (_t, sys, ctx, e) = sandbox();
    prompt(&sys, "k-rx", RX, "fix the build");
    sys.set_now(NOW + 600);
    sys.set_env("YO_SESSION_KEY", "");
    crate::events::delivered(&ctx, "rx", Via::Typed, "status?");
    sys.set_now(NOW + 601);
    prompt(&sys, "k-rx", RX, "status?");
    // Past the pairing window: not that message's delivery.
    sys.set_now(NOW + 601 + CLOSE_MS.unsigned_abs() / 1000 + 1);
    prompt(&sys, "k-rx", RX, "status?");
    assert_eq!(
        told(&of(&ctx, &e).said),
        [
            ("brief", "fix the build"),
            ("message", "status?"),
            ("prompt", "status?"),
        ]
    );
}

#[test]
fn a_harness_that_logs_no_prompts_has_its_brief_from_its_record_and_its_messages() {
    let (_t, sys, ctx, mut e) = sandbox();
    e.record.harness = Some("codex".into());
    e.record.created_at = Some(NOW as i64);
    ctx.ledger().write(&mut e).unwrap();
    sys.set_now(NOW + 60);
    crate::events::delivered(&ctx, "rx", Via::Typed, "status?");
    let got = of(&ctx, &e);
    assert!(!got.prompts);
    assert_eq!(
        told(&got.said),
        [("brief", "fix the build"), ("message", "status?")]
    );
    assert_eq!(got.said[0].ts(), NOW as i64 * 1000);
    let (_t, _sys, ctx, e) = sandbox();
    assert!(of(&ctx, &e).prompts);
}
