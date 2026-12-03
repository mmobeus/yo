use std::fs;
use std::sync::Arc;

use serde_json::{Value, json};
use yo_core::fake::{FakeSys, TempDir};
use yo_proto::{Done, Down, Error, Filter, Listing, Preview, Start, StartOptions, Sweep};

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
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
    }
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

#[test]
fn a_session_is_named_by_its_key_or_else_its_one_name_or_id() {
    let (t, sys) = home(&[
        ("k1", "alpha", "s-1"),
        ("k2", "twin", "s-2"),
        ("k3", "twin", "s-3"),
    ]);
    let ctx = Ctx::load(sys, t.path()).unwrap();
    let key = |s: &str| key_of(&ctx, s.into());
    assert_eq!(key("k1"), "k1");
    assert_eq!(key("alpha"), "k1");
    assert_eq!(key("s-3"), "k3");
    // Two named so, or none: left for the API to refuse.
    assert_eq!(key("twin"), "twin");
    assert_eq!(key("gone"), "gone");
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
