use std::fs;
use std::sync::Arc;

use serde_json::{Value, json};
use yo_core::fake::{FakeSys, TempDir};
use yo_proto::{
    Done, Down, Error, Filter, History, Listing, Message, MessageFilter, Preview, Start,
    StartOptions, Sweep,
};

use super::*;

/// A home with an empty config and these ledger records, `(key, name,
/// id)`.
fn home(records: &[(&str, &str, &str)]) -> (TempDir, Arc<FakeSys>) {
    let t = TempDir::new().unwrap();
    let h = t.path();
    fs::create_dir_all(h.join(".config/yo")).unwrap();
    fs::write(h.join(".config/yo/config.json"), "{}").unwrap();
    let ledger = h.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    for (key, name, id) in records {
        let dir = h.join(key);
        fs::create_dir_all(&dir).unwrap();
        let rec = json!({"worktree": dir, "sessionId": id, "name": name, "harness": "claude"});
        fs::write(ledger.join(format!("{key}.json")), rec.to_string()).unwrap();
    }
    let sys = Arc::new(FakeSys::new(h));
    (t, sys)
}

/// What the server writes back for these lines.
fn talk(sys: Arc<FakeSys>, cwd: &Path, lines: &[Value]) -> Vec<Value> {
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let mut out = Vec::new();
    serve(sys, cwd, &mut input.as_bytes(), &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn call(id: u64, name: &str, args: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
           "params": {"name": name, "arguments": args}})
}

/// A tool result's text, and whether it's an error.
fn text(reply: &Value) -> (String, bool) {
    let r = &reply["result"];
    (
        r["content"][0]["text"].as_str().unwrap().to_string(),
        r["isError"].as_bool().unwrap(),
    )
}

#[test]
fn it_answers_the_handshake_in_the_clients_revision_or_its_newest() {
    let (t, sys) = home(&[]);
    let init = |v: &str| {
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"protocolVersion": v, "capabilities": {},
                          "clientInfo": {"name": "t", "version": "0"}}})
    };
    let replies = talk(
        sys.clone(),
        t.path(),
        &[
            init("2025-06-18"),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
        ],
    );
    // The notification gets no answer.
    assert_eq!(replies.len(), 2);
    let r = &replies[0]["result"];
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(r["protocolVersion"], "2025-06-18");
    assert_eq!(r["serverInfo"]["name"], "yo");
    assert!(r["capabilities"]["tools"].is_object());
    assert_eq!(replies[1], json!({"jsonrpc": "2.0", "id": 2, "result": {}}));

    let replies = talk(sys, t.path(), &[init("1999-01-01")]);
    assert_eq!(replies[0]["result"]["protocolVersion"], REVISIONS[0]);
}

#[test]
fn what_isnt_a_request_it_knows_is_a_json_rpc_error() {
    let (t, sys) = home(&[]);
    let input = "not json\n[1]\n{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"resources/list\"}\n\
                 {\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{}}\n";
    let mut out = Vec::new();
    serve(sys, t.path(), &mut input.as_bytes(), &mut out).unwrap();
    let codes: Vec<(Value, i64)> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            (v["id"].clone(), v["error"]["code"].as_i64().unwrap())
        })
        .collect();
    assert_eq!(
        codes,
        [
            (Value::Null, PARSE),
            (Value::Null, INVALID),
            (json!(3), NO_METHOD),
            (json!(4), BAD_PARAMS),
        ]
    );
}

#[test]
fn it_lists_its_five_tools_and_none_answers_a_permission_prompt() {
    let (t, sys) = home(&[]);
    let replies = talk(
        sys,
        t.path(),
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})],
    );
    let tools = replies[0]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["sessions", "messages", "start", "send", "down"]);
    let read_only: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(read_only, ["sessions", "messages"]);
    // What Codex asks about: every tool that changes anything reaches
    // beyond yo or destroys, so it doesn't run unasked.
    let asked: Vec<&str> = tools
        .iter()
        .filter(|t| {
            t["annotations"]["openWorldHint"] == true || t["annotations"]["destructiveHint"] == true
        })
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(asked, ["start", "send", "down"]);
}

/// Each tool's schema, the model's side, says what its arguments' struct,
/// the server's side, takes: every property is one it reads, and the
/// required ones are those it can't do without.
#[test]
fn each_tools_schema_is_what_its_arguments_take() {
    fn takes(name: &str, args: Value) -> Result<(), String> {
        match name {
            "sessions" => parse::<SessionsArgs>(args).map(drop),
            "messages" => parse::<MessagesArgs>(args).map(drop),
            "start" => parse::<StartArgs>(args).map(drop),
            "send" => parse::<SendArgs>(args).map(drop),
            "down" => parse::<DownArgs>(args).map(drop),
            _ => panic!("no struct for {name}"),
        }
    }
    let tools = tools();
    for t in tools.as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        let props = schema["properties"].as_object().unwrap();
        let sample = |ty: &Value| match ty.as_str().unwrap() {
            "string" => json!("x"),
            "boolean" => json!(true),
            other => panic!("{name}: a {other} property"),
        };
        let all: serde_json::Map<String, Value> = props
            .iter()
            .map(|(k, v)| (k.clone(), sample(&v["type"])))
            .collect();
        takes(name, Value::Object(all.clone())).unwrap_or_else(|e| panic!("{name}: {e}"));
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|r| r.iter().map(|v| v.as_str().unwrap()).collect())
            .unwrap_or_default();
        let only: serde_json::Map<String, Value> = all
            .iter()
            .filter(|(k, _)| required.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        takes(name, Value::Object(only.clone())).unwrap_or_else(|e| panic!("{name}: {e}"));
        for r in &required {
            let mut without = only.clone();
            without.remove(*r);
            assert!(
                takes(name, Value::Object(without)).is_err(),
                "{name}: {r} is required, but its struct does without it"
            );
        }
    }
}

/// `send` and `down` take a session's name or id where only one session
/// has it, and turn it into its key before asking the API.
#[test]
fn send_and_down_take_a_name_for_its_key() {
    let (t, sys) = home(&[
        ("k1", "alpha", "s-1"),
        ("k2", "twin", "s-2"),
        ("k3", "twin", "s-3"),
    ]);
    let replies = talk(
        sys,
        t.path(),
        &[
            // Sent first: the down tears it down.
            call(1, "send", json!({"session": "s-1", "text": "hi"})),
            call(2, "down", json!({"session": "alpha"})),
            call(3, "down", json!({"session": "twin"})),
        ],
    );
    for r in &replies[..2] {
        let (out, _) = text(r);
        assert!(!out.contains("no session"), "{out}");
    }
    assert_eq!(
        text(&replies[2]),
        ("no session 'twin' in the ledger".into(), true)
    );
}

/// `send` goes through an unattended API: nobody's at the tab of a session
/// `yo mcp` types into, so a message to one yo can't tell is safe to type
/// unseen is refused, not typed with its tab brought forward.
#[test]
fn send_to_a_session_yo_cant_tell_about_is_refused() {
    let (t, sys) = home(&[("k1", "alpha", "s-1")]);
    let sessions = t.path().join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    let s = json!({"pid": 42, "sessionId": "s-1", "cwd": t.path().join("k1"),
                   "status": "thinking-hard"});
    fs::write(sessions.join("42.json"), s.to_string()).unwrap();
    sys.add_process(42, "claude", Some("ttys003"));
    let replies = talk(
        sys.clone(),
        t.path(),
        &[call(1, "send", json!({"session": "alpha", "text": "y"}))],
    );
    assert_eq!(
        text(&replies[0]),
        (
            "yo can't tell whether alpha is waiting on a prompt, so it didn't type your message: \
             with nobody at its tab, its Enter could answer one"
                .into(),
            true
        )
    );
    // Nothing typed or brought forward: no command but git's look at
    // where it runs.
    assert!(
        sys.calls().iter().all(|c| c.program == "git"),
        "{:?}",
        sys.calls()
    );
}

/// `messages` hands its `session` and `from` to `yo messages`' own
/// selection: to or from one session, or one and those it started.
#[test]
fn messages_select_by_session_and_by_who_it_started() {
    let (t, sys) = home(&[("k1", "alpha", "s-1"), ("k2", "beta", "s-2")]);
    // `child` reports to alpha.
    let ledger = t.path().join(".local/state/yo/sessions");
    let rec = json!({"worktree": t.path().join("child"), "sessionId": "s-3", "name": "child",
                     "harness": "claude", "from": "alpha"});
    fs::write(ledger.join("k3.json"), rec.to_string()).unwrap();
    let ctx = Ctx::load(sys.clone(), t.path()).unwrap();
    for to in ["alpha", "beta", "child"] {
        yo_core::events::delivered(&ctx, to, yo_core::events::Via::Typed, &format!("to {to}"));
    }
    let replies = talk(
        sys,
        t.path(),
        &[
            call(1, "messages", json!({"session": "alpha"})),
            call(2, "messages", json!({"from": "alpha"})),
            call(3, "messages", json!({"to": "alpha"})),
        ],
    );
    let tos = |r: &Value| {
        let (out, err) = text(r);
        assert!(!err, "{out}");
        let v: Value = serde_json::from_str(&out).unwrap();
        v["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["to"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(tos(&replies[0]), ["alpha"]);
    assert_eq!(tos(&replies[1]), ["alpha", "child"]);
    let (out, err) = text(&replies[2]);
    assert!(
        err && out.starts_with("bad arguments: unknown field `to`"),
        "{out}"
    );
}

#[test]
fn sessions_and_messages_are_the_ledgers_as_data() {
    let (t, sys) = home(&[("k1", "alpha", "s-1")]);
    let replies = talk(
        sys,
        t.path(),
        &[
            call(1, "sessions", json!({})),
            call(2, "messages", Value::Null),
            call(3, "sessions", json!({"nope": true})),
            call(4, "nothing", json!({})),
        ],
    );
    let (out, err) = text(&replies[0]);
    assert!(!err);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["sessions"][0]["key"], "k1");
    assert_eq!(v["sessions"][0]["name"], "alpha");
    let (out, err) = text(&replies[1]);
    assert!(!err);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"messages": []})
    );
    // What the model got wrong comes back to it as a tool error.
    let (out, err) = text(&replies[2]);
    assert!(
        err && out.starts_with("bad arguments: unknown field `nope`"),
        "{out}"
    );
    assert_eq!(text(&replies[3]), ("no tool nothing".into(), true));
}

/// The yo API, recording what it's asked, its preview saying `go`.
#[derive(Default)]
struct Rec {
    asked: Vec<String>,
    go: bool,
}

impl Api for Rec {
    fn sessions(&mut self, f: &Filter) -> Result<Listing, Error> {
        self.asked.push(format!("{f:?}"));
        Ok(Listing::default())
    }
    fn focus(&mut self, _: &str) -> Result<Done, Error> {
        unreachable!()
    }
    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error> {
        self.asked.push(format!("send {key} {text}"));
        Ok(Done {
            notes: vec!["sent".into()],
        })
    }
    fn resume(&mut self, _: &str) -> Result<Done, Error> {
        unreachable!()
    }
    fn down_preview(&mut self, d: &Down) -> Result<Preview, Error> {
        self.asked.push(format!("preview {d:?}"));
        Ok(Preview {
            lines: vec!["would tear down c1".into()],
            go: self.go,
            keys: vec!["c1".into()],
        })
    }
    fn down(&mut self, d: &Down) -> Result<Done, Error> {
        self.asked.push(format!("down {d:?}"));
        Ok(Done::default())
    }
    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        unreachable!()
    }
    fn sweep(&mut self, _: &[String]) -> Result<Done, Error> {
        unreachable!()
    }
    fn start_options(&mut self) -> Result<StartOptions, Error> {
        unreachable!()
    }
    fn start(&mut self, s: &Start) -> Result<Done, Error> {
        self.asked.push(format!("{s:?}"));
        Ok(Done::default())
    }
    fn messages(&mut self, _: &MessageFilter) -> Result<Vec<Message>, Error> {
        unreachable!("yo mcp reads messages from the core")
    }
    fn history(&mut self, _: &str) -> Result<History, Error> {
        unreachable!("yo mcp has no history tool")
    }
}

#[test]
fn each_tool_asks_the_api_what_its_arguments_say() {
    let mut api = Rec::default();
    let filter = json!({"needsMe": true, "repo": "yo", "harness": "codex", "from": "boss"});
    on_api(&mut api, "sessions", filter).unwrap();
    let brief = "fix #3: it's \"quoted\"\nand on two lines";
    let start = json!({"brief": brief, "name": "issue_3", "repo": "yo", "profile": "p",
                       "harness": "codex", "model": "m", "title": "T", "background": true,
                       "from": "boss"});
    on_api(&mut api, "start", start).unwrap();
    let sent = on_api(&mut api, "send", json!({"session": "k1", "text": "hi"})).unwrap();
    assert_eq!(sent, json!({"notes": ["sent"]}));
    let want_filter = Filter {
        needs_me: true,
        repo: Some("yo".into()),
        harness: Some("codex".into()),
        from: Some("boss".into()),
    };
    let want_start = Start {
        repo: Some("yo".into()),
        profile: Some("p".into()),
        harness: Some("codex".into()),
        model: Some("m".into()),
        background: true,
        title: Some("T".into()),
        input: Some("issue_3".into()),
        brief: brief.into(),
        from: Some("boss".into()),
    };
    assert_eq!(
        api.asked,
        [
            format!("{want_filter:?}"),
            format!("{want_start:?}"),
            "send k1 hi".to_string(),
        ]
    );
    // A brief is required.
    assert!(on_api(&mut api, "start", json!({})).is_err());
}

#[test]
fn down_tears_down_what_its_preview_found_or_nothing() {
    let preview = |children| Down {
        key: "k1".into(),
        children,
        only: None,
    };
    let mut api = Rec::default();
    let e = on_api(&mut api, "down", json!({"session": "k1", "children": true})).unwrap_err();
    assert_eq!(e, "would tear down c1");
    assert_eq!(api.asked, [format!("preview {:?}", preview(true))]);

    let mut api = Rec {
        go: true,
        ..Rec::default()
    };
    let did = on_api(&mut api, "down", json!({"session": "k1", "children": true})).unwrap();
    assert_eq!(did, json!({"plan": ["would tear down c1"], "notes": []}));
    let only = Down {
        only: Some(vec!["c1".into()]),
        ..preview(true)
    };
    assert_eq!(
        api.asked,
        [
            format!("preview {:?}", preview(true)),
            format!("down {only:?}")
        ]
    );
    let mut api = Rec {
        go: true,
        ..Rec::default()
    };
    on_api(&mut api, "down", json!({"session": "k1"})).unwrap();
    assert_eq!(api.asked[1], format!("down {:?}", preview(false)));
}
