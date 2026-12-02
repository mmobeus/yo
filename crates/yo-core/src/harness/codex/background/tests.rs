//! Codex's background mode against the fake app-server: what it asks yo's
//! server, in what order.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::fake::{FakeSys, TempDir};
use crate::harness::codex::server::tests::running;

const ID: &str = "01a23451-f5c0-70c3-9fa8-f40b2e9221b4";
const TURN: &str = "01a23453-d3ae-7633-8e32-1f0b8a5dc6ea";

struct T {
    t: TempDir,
    sys: Arc<FakeSys>,
    _l: std::os::unix::net::UnixListener,
}

impl T {
    fn new() -> T {
        let t = TempDir::new().unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        let l = running(&sys, t.path(), "0.172.0");
        T { t, sys, _l: l }
    }

    fn ctx(&self) -> Ctx {
        Ctx::load(self.sys.clone(), self.t.path()).unwrap()
    }

    /// The requests after the opening `initialize`, with their params.
    fn asked(&self) -> Vec<(String, serde_json::Value)> {
        self.sys
            .sent()
            .into_iter()
            .filter(|m| m.get("id").is_some() && m["method"] != "initialize")
            .map(|m| {
                (
                    m["method"].as_str().unwrap().to_string(),
                    m["params"].clone(),
                )
            })
            .collect()
    }
}

fn spec() -> SessionSpec {
    SessionSpec {
        command: "codex -c x=1".into(),
        dir: PathBuf::from("/w/feat"),
        name: "feat".into(),
        id: None,
        model: Some("gpt-x".into()),
        persona: None,
        codename: "Plucky Gary".into(),
        first_message: Some("do it".into()),
        settings: None,
        remote_control: None,
        args: vec!["-c".into(), "tui.status_line=[]".into()],
    }
}

#[test]
fn starting_is_a_thread_and_its_first_turn() {
    let t = T::new();
    let c = t.ctx();
    t.sys.reply("thread/start", json!({"thread": {"id": ID}}));
    t.sys.reply("turn/start", json!({"turn": {"id": TURN}}));
    let BgCall::Server(call) = CodexBackground.start(&spec()) else {
        panic!()
    };
    // The command's flags are the TUI's: the server runs the program.
    assert!(
        call.line()
            .starts_with("codex app-server (yo's): a new thread in /w/feat on gpt-x")
    );
    let id = CodexBackground.call(&c, &call, &mut Vec::new()).unwrap();
    assert_eq!(id.as_deref(), Some(ID));
    let asked = t.asked();
    assert_eq!(asked[0].0, "thread/start");
    assert_eq!(asked[0].1["cwd"], "/w/feat");
    assert_eq!(asked[0].1["model"], "gpt-x");
    assert!(
        asked[0].1["developerInstructions"]
            .as_str()
            .unwrap()
            .starts_with("Your codename for this session is \"Plucky Gary\"."),
        "{asked:?}"
    );
    // Approvals and the sandbox are left to Codex's config, as a TUI's.
    assert!(asked[0].1.get("approvalPolicy").is_none());
    assert!(asked[0].1.get("sandbox").is_none());
    assert_eq!(asked[1].0, "turn/start");
    assert_eq!(
        asked[1].1,
        json!({"threadId": ID, "input": [{"type": "text", "text": "do it"}]})
    );
}

#[test]
fn a_start_without_a_thread_id_fails() {
    let t = T::new();
    let c = t.ctx();
    t.sys
        .reply("thread/start", json!({"thread": {"id": "a;b"}}));
    let BgCall::Server(call) = CodexBackground.start(&spec()) else {
        panic!()
    };
    let e = CodexBackground
        .call(&c, &call, &mut Vec::new())
        .unwrap_err();
    assert!(
        e.to_string().contains("didn't say the new thread's id"),
        "{e}"
    );
    // No turn for a thread yo can't name.
    assert!(!t.sys.sent_methods().contains(&"turn/start".to_string()));

    // Or an error from the server, as it gave it.
    t.sys.reply_error("thread/start", "no model");
    let e = CodexBackground
        .call(&c, &call, &mut Vec::new())
        .unwrap_err();
    assert_eq!(e.to_string(), "yo's Codex server: thread/start: no model");
}

#[test]
fn a_message_steers_a_running_turn_or_starts_one() {
    let t = T::new();
    let c = t.ctx();
    t.sys.reply(
        "thread/resume",
        json!({"thread": {"id": ID, "turns": [{"id": "old", "status": "completed"}, {"id": TURN, "status": "inProgress"}]}}),
    );
    t.sys.reply("turn/steer", json!({"turnId": TURN}));
    let how = CodexBackground
        .send(&c, "codex", ID, "and this", &mut Vec::new())
        .unwrap();
    assert_eq!(how, "into its running turn");
    let asked = t.asked();
    assert_eq!(asked[0], ("thread/resume".into(), json!({"threadId": ID})));
    assert_eq!(
        asked[1],
        (
            "turn/steer".into(),
            json!({"threadId": ID, "expectedTurnId": TURN, "input": [{"type": "text", "text": "and this"}]})
        )
    );

    // Steering refused while the turn still runs: a start joins it.
    t.sys.reply_error("turn/steer", "not steerable yet");
    t.sys.reply("turn/start", json!({"turn": {"id": TURN}}));
    let how = CodexBackground
        .send(&c, "codex", ID, "and that", &mut Vec::new())
        .unwrap();
    assert_eq!(how, "into its running turn");

    // Idle (or the turn ended meanwhile): a new turn.
    t.sys.reply("turn/start", json!({"turn": {"id": "new"}}));
    let how = CodexBackground
        .send(&c, "codex", ID, "next", &mut Vec::new())
        .unwrap();
    assert_eq!(how, "as a new turn");
    assert_eq!(t.asked().last().unwrap().0, "turn/start");
}

#[test]
fn stopping_interrupts_its_turn_if_its_loaded() {
    let t = T::new();
    let c = t.ctx();
    let stop = CodexBackground.stop("codex", ID);
    let BgCall::Server(call) = &stop else {
        panic!()
    };
    // Not loaded: nothing to do.
    CodexBackground.call(&c, call, &mut Vec::new()).unwrap();
    assert_eq!(t.sys.sent_methods(), ["initialize", "thread/loaded/list"]);

    t.sys.reply("thread/loaded/list", json!({"data": [ID]}));
    t.sys.reply(
        "thread/read",
        json!({"thread": {"id": ID, "turns": [{"id": TURN, "status": "inProgress"}]}}),
    );
    t.sys.reply("turn/interrupt", json!({}));
    CodexBackground.call(&c, call, &mut Vec::new()).unwrap();
    let asked = t.asked();
    assert_eq!(
        asked[asked.len() - 2..],
        [
            (
                "thread/read".to_string(),
                json!({"threadId": ID, "includeTurns": true})
            ),
            (
                "turn/interrupt".to_string(),
                json!({"threadId": ID, "turnId": TURN})
            ),
        ]
    );

    // From inside its own turn: left to end, nothing asked.
    let before = t.sys.sent().len();
    let ending = ServerCall::Stop {
        program: "codex".into(),
        id: ID.into(),
        ending: true,
    };
    CodexBackground.call(&c, &ending, &mut Vec::new()).unwrap();
    assert_eq!(t.sys.sent().len(), before);
}

#[test]
fn stopping_uses_the_server_as_it_is() {
    // yo's server runs `codex`, with this thread's turn running, and the
    // session's command is another Codex home's: a start or a send is
    // refused there, but its turn is still stopped (#177).
    let t = T::new();
    let c = t.ctx();
    t.sys.answer_ok(
        "sh",
        &["-c", "CODEX_HOME=/c codex --version"],
        "codex-cli 0.171.0\n",
    );
    t.sys.reply("thread/loaded/list", json!({"data": [ID]}));
    t.sys.reply(
        "thread/read",
        json!({"thread": {"id": ID, "turns": [{"id": TURN, "status": "inProgress"}]}}),
    );
    t.sys.reply("turn/interrupt", json!({}));
    let BgCall::Server(call) = CodexBackground.stop("CODEX_HOME=/c codex", ID) else {
        panic!()
    };
    let mut notes = Vec::new();
    CodexBackground.call(&c, &call, &mut notes).unwrap();
    assert_eq!(
        t.asked().last().unwrap(),
        &(
            "turn/interrupt".to_string(),
            json!({"threadId": ID, "turnId": TURN})
        )
    );
    assert!(notes.is_empty(), "{notes:?}");
    assert!(t.sys.signals().is_empty());
    assert!(t.sys.spawned().is_empty());
}

#[test]
fn stopping_with_no_server_starts_none() {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    let c = Ctx::load(sys.clone(), t.path()).unwrap();
    let BgCall::Server(call) = CodexBackground.stop("codex", ID) else {
        panic!()
    };
    CodexBackground.call(&c, &call, &mut Vec::new()).unwrap();
    assert!(sys.spawned().is_empty());
    assert!(sys.sent().is_empty());
}

#[test]
fn taking_over_is_the_tui_on_yos_server() {
    let t = T::new();
    let argv = CodexBackground.take_over(&*t.sys, "CODEX_HOME=/c codex --no-daemon", ID);
    let sock = server::Files::new(&*t.sys).sock;
    assert_eq!(
        argv.line(),
        format!(
            "CODEX_HOME=/c codex --remote unix://{} resume {ID}",
            sock.display()
        )
    );
    assert!(CodexBackground.taking_over(&format!("codex --remote unix:///s resume {ID}"), ID));
    assert!(!CodexBackground.taking_over(&format!("codex resume {ID}"), ID));
    assert!(!CodexBackground.taking_over("codex --remote unix:///s resume other", ID));
    // Nothing to wake: it loads again when it's needed.
    assert_eq!(CodexBackground.wake("codex", ID), None);
}

#[test]
fn no_server_no_send() {
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    let c = Ctx::load(sys.clone(), t.path()).unwrap();
    // Not running, and the one yo starts never listens (the fake).
    let e = CodexBackground
        .send(&c, "codex", ID, "hi", &mut Vec::new())
        .unwrap_err();
    assert!(
        e.to_string().starts_with("yo's Codex server didn't start"),
        "{e}"
    );
    assert_eq!(sys.spawned().len(), 1);
}
