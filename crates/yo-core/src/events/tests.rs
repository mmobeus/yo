use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

use super::*;
use crate::fake::{FakeSys, TempDir};
use crate::ledger::{Key, Record};

/// 2026-11-29T12:00:00Z
const NOW: u64 = 1_795_953_600;

fn sandbox() -> (TempDir, Arc<FakeSys>, Paths) {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    sys.set_now(NOW);
    let paths = Paths::new(&*sys);
    (t, sys, paths)
}

fn lines(paths: &Paths) -> Vec<Value> {
    let text = fs::read_to_string(paths.events().join("2026-11-29.jsonl")).unwrap_or_default();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn config(paths: &Paths, text: &str) {
    fs::create_dir_all(paths.config.parent().unwrap()).unwrap();
    fs::write(&paths.config, text).unwrap();
}

const PROMPT: &str =
    r#"{"hook_event_name":"UserPromptSubmit","session_id":"s","cwd":"/w","prompt":"fix it"}"#;

#[test]
fn a_hook_logs_one_private_line_per_event() {
    let (_t, sys, paths) = sandbox();
    sys.set_env("YO_SESSION_KEY", "k");
    sys.push_ids(["m1"]);
    hook(sys.clone(), None, PROMPT);
    hook(
        sys.clone(),
        None,
        r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"Bash",
            "tool_input":{"command":"cargo test","description":"Run tests"},"tool_response":"x"}"#,
    );
    hook(
        sys.clone(),
        None,
        r#"{"hook_event_name":"Stop","session_id":"s"}"#,
    );
    let got = lines(&paths);
    assert_eq!(
        got[0],
        json!({"v": 1, "ts": NOW * 1000, "machine": "m1", "harness": "claude",
               "session": "s", "key": "k", "kind": "prompt", "text": "fix it"})
    );
    assert_eq!(got[1]["kind"], "tool_used");
    assert_eq!(got[1]["tool"], "Bash");
    assert_eq!(got[1]["summary"], "Run tests");
    assert_eq!(got[2]["kind"], "idle");
    assert_eq!(got.len(), 3);
    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(paths.events()), 0o700);
    assert_eq!(mode(paths.events().join("2026-11-29.jsonl")), 0o600);
}

#[test]
fn a_start_updates_the_ledger_and_is_logged() {
    let (t, sys, paths) = sandbox();
    let ledger = Ledger::new(sys.clone(), paths.clone());
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: t.path().join("w"),
            ..Record::default()
        },
    };
    ledger.write(&mut e).unwrap();
    sys.set_env("YO_SESSION_KEY", "k");
    hook(
        sys.clone(),
        None,
        r#"{"hook_event_name":"SessionStart","session_id":"s","cwd":"/w","source":"startup"}"#,
    );
    assert_eq!(ledger.all()[0].record.id(), Some("s"));
    assert_eq!(lines(&paths)[0]["kind"], "session_start");
    assert_eq!(lines(&paths)[0]["source"], "startup");
}

#[test]
fn text_is_one_short_printable_line() {
    assert_eq!(clean(" a\n\n b\t\u{1b}[2J\u{202e}c ", 200), "a b [2Jc");
    assert_eq!(clean("abcde", 5), "abcde");
    assert_eq!(clean("abcdef", 5), "abcd…");
    assert_eq!(clean(&"é ".repeat(500), 200).chars().count(), 200);

    let (_t, sys, paths) = sandbox();
    let long = "x\n".repeat(1000);
    let payload = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "prompt": long});
    hook(sys.clone(), None, &payload.to_string());
    let raw = fs::read_to_string(paths.events().join("2026-11-29.jsonl")).unwrap();
    assert_eq!(raw.matches('\n').count(), 1);
    assert_eq!(
        lines(&paths)[0]["text"].as_str().unwrap().chars().count(),
        200
    );
}

#[test]
fn text_can_be_turned_off_and_is_off_when_the_config_cant_be_read() {
    for (file, env, kept) in [
        (None, None, true),
        (Some(r#"{}"#), None, true),
        (Some(r#"{"defaults": {"eventText": true}}"#), None, true),
        (Some(r#"{"defaults": {"eventText": false}}"#), None, false),
        (
            Some(r#"{"defaults": {"eventText": false}}"#),
            Some("true"),
            true,
        ),
        (Some(r#"{"defaults": {"eventText": "nope"}}"#), None, false),
        (Some("{broken"), None, false),
        (None, Some("false"), false),
    ] {
        let (_t, sys, paths) = sandbox();
        if let Some(f) = file {
            config(&paths, f);
        }
        if let Some(v) = env {
            sys.set_env("YO_EVENT_TEXT", v);
        }
        hook(sys.clone(), None, PROMPT);
        hook(
            sys.clone(),
            None,
            r#"{"hook_event_name":"PostToolUse","session_id":"s","tool_name":"Bash",
                "tool_input":{"command":"secret"}}"#,
        );
        let got = lines(&paths);
        let want = |s: &str| if kept { s.to_string() } else { String::new() };
        assert_eq!(got[0]["text"], want("fix it"), "{file:?} {env:?}");
        assert_eq!(got[1]["summary"], want("secret"), "{file:?} {env:?}");
        assert_eq!(got[1]["tool"], "Bash");
    }
}

#[test]
fn every_status_line_run_is_logged_and_the_latest_shown() {
    let (_t, sys, paths) = sandbox();
    sys.set_env("YO_SESSION_KEY", "k");
    let run = |cost: &str, pct: &str| {
        usage(
            &*sys,
            &format!(
                r#"{{"session_id":"s","cost":{{"total_cost_usd":{cost}}},"context_window":{{"used_percentage":{pct}}}}}"#
            ),
        );
    };
    run("0.25", "10");
    run("0.25", "10");
    sys.set_now(NOW + 5);
    run("0.5", "null");
    usage(&*sys, "{broken");
    let got = lines(&paths);
    assert_eq!(got.len(), 3);
    assert_eq!(got[0]["kind"], "usage");
    assert_eq!(got[0]["cost_usd"], 0.25);
    assert_eq!(got[0]["context_pct"], 10.0);
    assert_eq!(got[0]["key"], "k");
    assert_eq!(got[2]["context_pct"], Value::Null);
    let focus = EventLog::new(&*sys, &paths).focus(&[("claude", "s")]);
    let f = &focus[&("claude".to_string(), "s".to_string())];
    // A context it didn't say this time keeps the last one, and usage
    // alone isn't activity.
    assert_eq!((f.cost_usd, f.context_pct), (Some(0.5), Some(10.0)));
    assert_eq!(f.activity, None);
}

#[test]
fn usage_written_out_of_order_keeps_the_latest() {
    let (_t, sys, paths) = sandbox();
    sys.set_env("YO_SESSION_KEY", "k");
    let run = |cost: &str, pct: &str| {
        usage(
            &*sys,
            &format!(
                r#"{{"session_id":"s","cost":{{"total_cost_usd":{cost}}},"context_window":{{"used_percentage":{pct}}}}}"#
            ),
        );
    };
    // The later run is written first, then an earlier one lands after it.
    sys.set_now(NOW + 5);
    run("0.5", "20");
    sys.set_now(NOW);
    run("0.25", "10");
    let focus = EventLog::new(&*sys, &paths).focus(&[("claude", "s")]);
    let f = &focus[&("claude".to_string(), "s".to_string())];
    assert_eq!((f.cost_usd, f.context_pct), (Some(0.5), Some(20.0)));
}

/// Each notification raised, as its title and text: through `osascript`,
/// as on macOS (the fake's system).
fn notifications(sys: &FakeSys) -> Vec<Vec<String>> {
    sys.calls()
        .into_iter()
        .filter(|c| c.program == "osascript")
        .map(|c| {
            assert_eq!(c.stdin.as_deref(), Some(NOTIFY.as_bytes()));
            assert_eq!(c.args[0], "-");
            c.args[1..].to_vec()
        })
        .collect()
}

const ASKS: &str = r#"{"hook_event_name":"Notification","session_id":"s","notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"}"#;

#[test]
fn a_session_needing_you_raises_a_notification_unless_turned_off() {
    let (t, sys, paths) = sandbox();
    let ledger = Ledger::new(sys.clone(), paths.clone());
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: t.path().join("w"),
            session_id: Some("s".into()),
            name: Some("my-fix".into()),
            title: Some("[api] Fix\nit".into()),
            ..Record::default()
        },
    };
    ledger.write(&mut e).unwrap();
    hook(sys.clone(), None, ASKS);
    // Only asking for a person raises one.
    hook(sys.clone(), None, PROMPT);
    hook(
        sys.clone(),
        None,
        r#"{"hook_event_name":"Notification","session_id":"s","notification_type":"idle_prompt"}"#,
    );
    assert_eq!(
        notifications(&sys),
        [["yo: my-fix needs you", "permission prompt · [api] Fix it"]]
    );
    assert_eq!(lines(&paths)[0]["kind"], "needs_input");

    // The record yo launched it for, by the key it was given, though the
    // id is one yo hasn't recorded yet.
    sys.set_env("YO_SESSION_KEY", "k");
    hook(sys.clone(), None, &ASKS.replace(r#""s""#, r#""s2""#));
    assert_eq!(
        notifications(&sys)[1],
        ["yo: my-fix needs you", "permission prompt · [api] Fix it"]
    );

    // A session the ledger doesn't hold.
    let (_t, sys, _) = sandbox();
    hook(sys.clone(), None, ASKS);
    assert_eq!(
        notifications(&sys),
        [["yo: a session needs you", "permission prompt"]]
    );

    // While `yo app` runs (its socket answers, and is the app's), it
    // notifies, not the hook; the event is logged still.
    let (_t, sys, paths, l) = with_app("{}");
    hook(sys.clone(), None, ASKS);
    assert!(notifications(&sys).is_empty());
    assert_eq!(lines(&paths)[0]["kind"], "needs_input");
    // Something else on its socket isn't the app: the hook notifies.
    sys.set_exe(80, Path::new("/opt/other/python3"));
    hook(sys.clone(), None, ASKS);
    assert_eq!(notifications(&sys).len(), 1);
    // Gone, its socket removed: the hook notifies.
    drop(l);
    fs::remove_file(paths.app_socket()).unwrap();
    hook(sys.clone(), None, ASKS);
    assert_eq!(notifications(&sys).len(), 2);

    for (file, env) in [
        (Some(r#"{"defaults": {"notify": false}}"#), None),
        (Some(r#"{"defaults": {"notify": true}}"#), Some("false")),
        (Some("{broken"), None),
    ] {
        let (_t, sys, paths) = sandbox();
        if let Some(f) = file {
            config(&paths, f);
        }
        if let Some(v) = env {
            sys.set_env("YO_NOTIFY", v);
        }
        hook(sys.clone(), None, ASKS);
        assert!(notifications(&sys).is_empty(), "{file:?} {env:?}");
        // Still logged.
        assert_eq!(lines(&paths)[0]["kind"], "needs_input");
    }
}

#[test]
fn off_macos_the_notification_goes_through_notify_send() {
    let (_t, sys, _paths) = sandbox();
    sys.set_os("linux");
    hook(sys.clone(), None, ASKS);
    let sent: Vec<_> = sys
        .calls()
        .into_iter()
        .filter(|c| c.program != "git")
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (sent[0].program.as_str(), &sent[0].args[..]),
        (
            "notify-send",
            &[
                "--app-name=yo".to_string(),
                "--".into(),
                "yo: a session needs you".into(),
                "permission prompt".into()
            ][..]
        )
    );
    // Without a notification service to answer, it doesn't hold the hook.
    assert_eq!(sent[0].timeout, Some(NOTIFY_WAIT));
}

#[test]
fn notify_send_gets_its_body_escaped_but_not_its_summary() {
    let (t, sys, paths) = sandbox();
    sys.set_os("linux");
    let ledger = Ledger::new(sys.clone(), paths.clone());
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: t.path().join("w"),
            session_id: Some("s".into()),
            name: Some("a&b".into()),
            title: Some(r#"<a href="x">Fix</a> & <img src=y>"#.into()),
            ..Record::default()
        },
    };
    ledger.write(&mut e).unwrap();
    hook(sys.clone(), None, ASKS);
    let sent: Vec<_> = sys
        .calls()
        .into_iter()
        .filter(|c| c.program == "notify-send")
        .collect();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        &sent[0].args[2..],
        [
            "yo: a&b needs you",
            r#"permission prompt · &lt;a href="x"&gt;Fix&lt;/a&gt; &amp; &lt;img src=y&gt;"#
        ]
    );

    // macOS shows text as text: nothing to escape.
    sys.set_os("macos");
    hook(sys.clone(), None, ASKS);
    assert_eq!(
        notifications(&sys),
        [[
            "yo: a&b needs you",
            r#"permission prompt · <a href="x">Fix</a> & <img src=y>"#
        ]]
    );
}

#[test]
fn bad_payloads_log_nothing() {
    let (_t, sys, paths) = sandbox();
    for p in [
        "",
        "null",
        "[]",
        "{",
        r#"{"session_id":"s"}"#,
        r#"{"hook_event_name":"Stop"}"#,
        r#"{"hook_event_name":"Stop","session_id":"s; rm -rf ~"}"#,
        r#"{"hook_event_name":"Nope","session_id":"s"}"#,
        r#"{"hook_event_name":"PostToolUse","session_id":"s"}"#,
    ] {
        hook(sys.clone(), Some("claude"), p);
    }
    hook(sys.clone(), Some("vim"), PROMPT);
    assert!(lines(&paths).is_empty());
}

#[test]
fn old_days_are_pruned_and_other_files_left() {
    let (_t, sys, paths) = sandbox();
    let dir = paths.events();
    fs::create_dir_all(&dir).unwrap();
    for f in [
        "2026-11-15.jsonl",
        "2026-11-16.jsonl",
        "2025-12-31.jsonl",
        "notes.txt",
        "2026-11-15.jsonl.bak",
    ] {
        fs::write(dir.join(f), "").unwrap();
    }
    // The day's first event prunes.
    hook(sys.clone(), None, PROMPT);
    let mut left: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "2026-11-15.jsonl.bak",
            "2026-11-16.jsonl",
            "2026-11-29.jsonl",
            "notes.txt"
        ]
    );
}

#[test]
fn a_lock_that_stays_taken_is_not_waited_on_for_long() {
    let (_t, sys, paths) = sandbox();
    hook(sys.clone(), None, PROMPT);
    let holder = fs::File::open(paths.events().join("2026-11-29.jsonl")).unwrap();
    holder.lock().unwrap();
    hook(sys.clone(), None, PROMPT);
    assert_eq!(lines(&paths).len(), 2);
    assert_eq!(sys.slept(), [Duration::from_millis(10); 20]);
}

#[test]
fn focus_is_the_latest_by_time_and_skips_bad_lines() {
    let (_t, sys, paths) = sandbox();
    let log = EventLog::new(&*sys, &paths);
    let event = |session: &str, ts: i64, kind: EventKind| Event {
        v: 1,
        ts,
        machine: MachineId("m".into()),
        harness: Some("claude".into()),
        session: Some(session.into()),
        key: None,
        kind,
    };
    let prompt = |t: &str| EventKind::Prompt { text: t.into() };
    let tool = |t: &str| EventKind::ToolUsed {
        tool: t.into(),
        summary: String::new(),
    };
    fs::create_dir_all(paths.events()).unwrap();
    let older = serde_json::to_string(&event("a", 1000, prompt("old"))).unwrap();
    fs::write(
        paths.events().join("2026-11-28.jsonl"),
        format!("{older}\n{{cut\n\n{{\"kind\":\"from_later\"}}\n"),
    )
    .unwrap();
    for ev in [
        event("a", 5000, prompt("new\u{1b}")),
        event("a", 9000, tool("Read")),
        // Written after, but earlier.
        event("a", 8000, tool("Bash")),
        event("b", 2000, EventKind::Idle),
        event("other", 9_999_000, prompt("not asked for")),
    ] {
        log.append(&ev).unwrap();
    }
    let got = log.focus(&[
        ("claude", "a"),
        ("claude", "b"),
        ("claude", "none"),
        ("codex", "a"),
    ]);
    assert_eq!(got.len(), 2);
    let a = &got[&("claude".to_string(), "a".to_string())];
    assert_eq!(a.prompt.as_deref(), Some("new"));
    assert_eq!(a.tool.as_deref(), Some("Read"));
    assert_eq!(a.tool_summary, None);
    assert_eq!(a.activity, Some(9));
    assert_eq!(
        got[&("claude".to_string(), "b".to_string())].activity,
        Some(2)
    );
}

const CODEX_ASKS: &str = r#"{"hook_event_name":"PermissionRequest","session_id":"c1","cwd":"/w","tool_name":"Bash","tool_input":{"command":"yo sessions"}}"#;

#[test]
fn codex_s_hooks_act_only_on_yo_s_sessions() {
    // Not in the ledger: Codex runs the hook for every session, so
    // nothing is logged, and nobody is notified.
    let (t, sys, paths) = sandbox();
    hook(sys.clone(), Some("codex"), CODEX_ASKS);
    hook(
        sys.clone(),
        Some("codex"),
        r#"{"hook_event_name":"SessionEnd","session_id":"c1","reason":"exit"}"#,
    );
    assert!(lines(&paths).is_empty());
    assert!(notifications(&sys).is_empty());

    // One of yo's: a permission prompt needs you.
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: t.path().join("w"),
            session_id: Some("c1".into()),
            harness: Some("codex".into()),
            name: Some("feat".into()),
            ..Record::default()
        },
    };
    Ledger::new(sys.clone(), paths.clone())
        .write(&mut e)
        .unwrap();
    hook(sys.clone(), Some("codex"), CODEX_ASKS);
    let got = lines(&paths);
    assert_eq!(
        (
            &got[0]["harness"],
            &got[0]["session"],
            &got[0]["kind"],
            &got[0]["why"]
        ),
        (
            &json!("codex"),
            &json!("c1"),
            &json!("needs_input"),
            &json!("permission_prompt")
        )
    );
    assert_eq!(
        notifications(&sys),
        [["yo: feat needs you", "permission prompt"]]
    );
    // Anything else of Codex's isn't logged.
    hook(
        sys.clone(),
        Some("codex"),
        r#"{"hook_event_name":"Stop","session_id":"c1"}"#,
    );
    assert_eq!(lines(&paths).len(), 1);

    // Another Codex session started inside this one (a `codex exec`) has
    // its key, but not its id: not yo's.
    sys.set_env("YO_SESSION_KEY", "k");
    hook(sys.clone(), Some("codex"), &CODEX_ASKS.replace("c1", "c2"));
    assert_eq!(lines(&paths).len(), 1);
    assert_eq!(notifications(&sys).len(), 1);

    // Its own end is logged.
    hook(
        sys.clone(),
        Some("codex"),
        r#"{"hook_event_name":"SessionEnd","session_id":"c1","reason":"other"}"#,
    );
    let got = lines(&paths);
    assert_eq!(
        (&got[1]["session"], &got[1]["kind"], &got[1]["reason"]),
        (&json!("c1"), &json!("session_end"), &json!("other"))
    );
}

#[test]
fn a_codex_end_gives_a_record_its_id_only_from_its_launch() {
    let (t, sys, paths) = sandbox();
    let dir = t.path().join("w");
    fs::create_dir_all(&dir).unwrap();
    let ledger = Ledger::new(sys.clone(), paths.clone());
    let put = |key: &str, codename: Option<&str>| {
        let mut e = crate::ledger::Entry {
            key: Key(key.into()),
            record: Record {
                worktree: dir.clone(),
                harness: Some("codex".into()),
                codename: codename.map(str::to_string),
                created_at: Some(NOW as i64 - 60),
                ..Record::default()
            },
        };
        ledger.write(&mut e).unwrap();
    };
    put("k", Some("Plucky Gary"));
    put("old", None);
    let fake = crate::fake::FakeCodex { sys: &sys };
    let at = "2026-11-29T11:59:30.000Z";
    fake.rollout("2026/11/29", "nested", &dir, at, "exec", "");
    fake.rollout("2026/11/29", "c1", &dir, at, "cli", "Plucky Gary");
    fake.rollout("2026/11/29", "other", &dir, at, "cli", "Jolly Hen");
    let end = |id: &str| {
        hook(
            sys.clone(),
            Some("codex"),
            &format!(r#"{{"hook_event_name":"SessionEnd","session_id":"{id}","reason":"exit"}}"#),
        );
    };
    let get = |key: &str| {
        let r = ledger
            .all()
            .into_iter()
            .find(|e| e.key.0 == key)
            .unwrap()
            .record;
        (r.session_id, r.ended_at.is_some())
    };

    // A `codex exec` run inside the session has its key, but isn't the
    // launch's session: the record keeps waiting for its own.
    sys.set_env("YO_SESSION_KEY", "k");
    end("nested");
    assert_eq!(get("k"), (None, false));
    // Nor is a launch's session under another codename.
    end("other");
    assert_eq!(get("k"), (None, false));
    // Nor is a session Codex has no rollout of.
    end("c9");
    assert_eq!(get("k"), (None, false));
    // Its own end: it takes the id, and has ended.
    end("c1");
    assert_eq!(get("k"), (Some("c1".into()), true));

    // A record with no codename has nothing to tie an end to.
    sys.set_env("YO_SESSION_KEY", "old");
    end("c1");
    assert_eq!(get("old"), (None, false));
}

#[test]
fn a_codex_prompt_is_yo_s_before_the_id_only_from_its_launch() {
    let (t, sys, paths) = sandbox();
    let dir = t.path().join("w");
    fs::create_dir_all(&dir).unwrap();
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: dir.clone(),
            harness: Some("codex".into()),
            name: Some("feat".into()),
            codename: Some("Plucky Gary".into()),
            created_at: Some(NOW as i64 - 60),
            ..Record::default()
        },
    };
    Ledger::new(sys.clone(), paths.clone())
        .write(&mut e)
        .unwrap();
    let fake = crate::fake::FakeCodex { sys: &sys };
    let at = "2026-11-29T11:59:30.000Z";
    fake.rollout("2026/11/29", "nested", &dir, at, "exec", "");
    fake.rollout("2026/11/29", "c1", &dir, at, "cli", "Plucky Gary");
    sys.set_env("YO_SESSION_KEY", "k");

    // A `codex exec` run inside the session, before the record has its id,
    // has its key but isn't the launch's: not logged, nobody notified.
    hook(
        sys.clone(),
        Some("codex"),
        &CODEX_ASKS.replace("c1", "nested"),
    );
    // Nor is a session Codex has no rollout of.
    hook(sys.clone(), Some("codex"), &CODEX_ASKS.replace("c1", "c9"));
    assert!(lines(&paths).is_empty());
    assert!(notifications(&sys).is_empty());

    // The launch's own session is yo's, though the record has no id yet.
    hook(sys.clone(), Some("codex"), CODEX_ASKS);
    let got = lines(&paths);
    assert_eq!(
        (got.len(), &got[0]["session"], &got[0]["kind"]),
        (1, &json!("c1"), &json!("needs_input"))
    );
    assert_eq!(
        notifications(&sys),
        [["yo: feat needs you", "permission prompt"]]
    );
}

#[test]
fn a_day_that_cant_be_read_leaves_needs_input_incomplete() {
    let (_t, sys, paths) = sandbox();
    let log = EventLog::new(&*sys, &paths);
    hook(sys.clone(), None, ASKS);
    let s = [("claude", "s")];
    let n = log.needs_input(&s);
    assert_eq!((n.asked.len(), n.complete), (1, true));
    // A day's name that isn't a file (a directory reads as no file on any
    // system, as root too): a prompt logged there would go unseen. What
    // the other days logged is still there.
    fs::create_dir(paths.events().join("2026-11-28.jsonl")).unwrap();
    let n = log.needs_input(&s);
    assert_eq!((n.asked.len(), n.complete), (1, false));
    let mut n = 0;
    log.each(|_| n += 1);
    assert_eq!(n, 1);
    // No log at all has no prompt in it.
    let (_t, sys, paths) = sandbox();
    let n = EventLog::new(&*sys, &paths).needs_input(&s);
    assert!(n.asked.is_empty() && n.complete);
}

#[test]
fn another_session_s_message_is_not_the_last_prompt() {
    let (t, sys, paths) = sandbox();
    let ledger = Ledger::new(sys.clone(), paths.clone());
    let mut e = crate::ledger::Entry {
        key: Key("k".into()),
        record: Record {
            worktree: t.path().join("w"),
            name: Some("rx".into()),
            ..Record::default()
        },
    };
    ledger.write(&mut e).unwrap();
    sys.set_env("YO_SESSION_KEY", "k");
    hook(sys.clone(), None, PROMPT);
    sys.set_now(NOW + 1);
    // No session_title: its own name is its ledger record's.
    let message = json!({"hook_event_name": "UserPromptSubmit", "session_id": "s",
        "prompt": "<cross-session-message from-name=\"tx\">\nping\n</cross-session-message>"});
    hook(sys.clone(), None, &message.to_string());
    let got = lines(&paths);
    assert_eq!(got[1]["kind"], "message");
    assert_eq!(
        (
            &got[1]["dir"],
            &got[1]["from"],
            &got[1]["to"],
            &got[1]["text"]
        ),
        (
            &json!("received"),
            &json!("tx"),
            &json!("rx"),
            &json!("ping")
        )
    );
    let focus = EventLog::new(&*sys, &paths).focus(&[("claude", "s")]);
    let f = &focus[&("claude".to_string(), "s".to_string())];
    assert_eq!(f.prompt.as_deref(), Some("fix it"));
    assert_eq!(f.activity, Some(NOW as i64 + 1));
}

const CLAUDE_ASKS: &str = r#"{"hook_event_name":"PermissionRequest","session_id":"s1","cwd":"/w","tool_name":"Bash","tool_input":{"command":"rm -rf build","description":"Clean"}}"#;

/// A sandbox whose state directory is short enough for a socket, with the
/// app listening there (as process 80, the app beside the fake's yo),
/// answering `reply`. Keep the listener.
fn with_app(
    reply: &str,
) -> (
    TempDir,
    Arc<FakeSys>,
    Paths,
    std::os::unix::net::UnixListener,
) {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    sys.set_now(NOW);
    sys.set_env("XDG_STATE_HOME", &t.path().join("s").to_string_lossy());
    let paths = Paths::new(&*sys);
    let sock = paths.app_socket();
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    fs::set_permissions(sock.parent().unwrap(), fs::Permissions::from_mode(0o700)).unwrap();
    let l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600)).unwrap();
    sys.add_process(80, "yo-app", None);
    sys.set_exe(80, &crate::approvals::app_exe(&sys.exe()).unwrap());
    sys.app_listen(&sock, 80, Some(reply));
    (t, sys, paths, l)
}

fn yo_s(sys: &Arc<FakeSys>, paths: &Paths, key: &str, rec: Record) {
    let mut e = crate::ledger::Entry {
        key: Key(key.into()),
        record: rec,
    };
    Ledger::new(sys.clone(), paths.clone())
        .write(&mut e)
        .unwrap();
}

#[test]
fn a_prompt_goes_to_the_app_only_from_yo_s_sessions_and_where_waiting_hides_none() {
    let (t, sys, paths, _l) = with_app(r#"{"id":"{id}","allow":true}"#);
    let allowed = Some(crate::approvals::decision(true));

    // Claude, one of yo's: asked, with the tool's whole input, and its
    // answer printed. Nothing's logged: Claude says itself that it waits.
    yo_s(
        &sys,
        &paths,
        "k1",
        Record {
            worktree: t.path().join("w"),
            session_id: Some("s1".into()),
            name: Some("feat".into()),
            ..Record::default()
        },
    );
    sys.push_ids(["r1"]);
    assert_eq!(hook(sys.clone(), None, CLAUDE_ASKS).print, allowed);
    let got: Vec<yo_proto::approval::Ask> = sys
        .app_got()
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        got,
        [yo_proto::approval::Ask {
            id: "r1".into(),
            key: "k1".into(),
            name: Some("feat".into()),
            harness: "claude".into(),
            tool: "Bash".into(),
            input: "{\n  \"command\": \"rm -rf build\",\n  \"description\": \"Clean\"\n}".into(),
            cwd: "/w".into(),
            shown_elsewhere: true,
        }]
    );
    assert!(lines(&paths).is_empty());

    // Not yo's: not asked.
    let out = hook(sys.clone(), None, &CLAUDE_ASKS.replace("s1", "s9"));
    assert_eq!(out, Hooked::default());
    assert_eq!(sys.app_got().len(), 1);

    // Codex in a tab hides its own prompt while a hook runs: needs you is
    // logged, and the app isn't asked.
    let codex = Record {
        worktree: t.path().join("c"),
        session_id: Some("c1".into()),
        harness: Some("codex".into()),
        ..Record::default()
    };
    yo_s(&sys, &paths, "k2", codex.clone());
    assert_eq!(hook(sys.clone(), Some("codex"), CODEX_ASKS).print, None);
    assert_eq!(sys.app_got().len(), 1);
    assert_eq!(lines(&paths).len(), 1);

    // Codex in the background shows it to no one: logged, then asked.
    yo_s(
        &sys,
        &paths,
        "k2",
        Record {
            background: Some("c1".into()),
            ..codex
        },
    );
    assert_eq!(hook(sys.clone(), Some("codex"), CODEX_ASKS).print, allowed);
    assert_eq!(sys.app_got().len(), 2);
    // Codex shows its prompt nowhere else while the hook waits.
    let asked: yo_proto::approval::Ask = serde_json::from_str(&sys.app_got()[1]).unwrap();
    assert!(!asked.shown_elsewhere);
    assert_eq!(lines(&paths).len(), 2);
}

#[test]
fn with_no_app_or_no_answer_the_harness_s_prompt_stands() {
    // No app.
    let (t, sys, paths) = sandbox();
    yo_s(
        &sys,
        &paths,
        "k1",
        Record {
            worktree: t.path().join("w"),
            session_id: Some("s1".into()),
            ..Record::default()
        },
    );
    assert_eq!(hook(sys.clone(), None, CLAUDE_ASKS), Hooked::default());

    // An answer to something else: no decision, and why on stderr.
    let (t, sys, paths, _l) = with_app(r#"{"id":"other","allow":true}"#);
    yo_s(
        &sys,
        &paths,
        "k1",
        Record {
            worktree: t.path().join("w"),
            session_id: Some("s1".into()),
            ..Record::default()
        },
    );
    let out = hook(sys.clone(), None, CLAUDE_ASKS);
    assert_eq!(out.print, None);
    assert!(
        out.warning
            .unwrap()
            .starts_with("yo: no answer from the app: ")
    );
}
