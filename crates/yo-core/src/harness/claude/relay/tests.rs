use std::sync::Arc;

use super::*;
use crate::fake::{FakeSys, TempDir, failed, ok, timed_out};

/// A relay's stream-json, as Claude Code 2.1.333 wrote it (trimmed): a
/// `SendMessage` call to `to` with `message`, and its result, `success`.
fn stream(to: &str, message: &str, success: bool, said: &str) -> String {
    let call = serde_json::json!({
        "type": "assistant",
        "message": {"content": [
            {"type": "thinking", "thinking": ""},
            {"type": "tool_use", "id": "toolu_1", "name": "SendMessage",
             "input": {"to": to, "message": message, "summary": "Relay", "type": "message",
                       "recipient": to, "recipient_kind": "name"}}
        ]}
    });
    let inner = serde_json::json!({"success": success, "message": said}).to_string();
    let result = serde_json::json!({
        "type": "user",
        "message": {"content": [
            {"tool_use_id": "toolu_1", "type": "tool_result",
             "content": [{"type": "text", "text": inner}]}
        ]}
    });
    [
        r#"{"type":"system","subtype":"init","tools":["ListAgents","SendMessage"]}"#.to_string(),
        call.to_string(),
        r#"{"type":"rate_limit_event"}"#.to_string(),
        result.to_string(),
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Sent."}]}}"#
            .to_string(),
        r#"{"type":"result","subtype":"success","total_cost_usd":0.002}"#.to_string(),
    ]
    .join("\n")
}

const TEXT: &str = "hi: \"quotes\" & $dollar\nline two";

#[test]
fn delivered_only_as_asked() {
    assert_eq!(
        check(&stream("feat", TEXT, true, "in feat's inbox"), "feat", TEXT),
        Ok(())
    );
    // The tool said no.
    assert_eq!(
        check(
            &stream(
                "nosuch",
                TEXT,
                false,
                "No agent named 'nosuch' is reachable.\nUse ListAgents"
            ),
            "nosuch",
            TEXT
        ),
        Err("SendMessage failed: No agent named 'nosuch' is reachable.".to_string())
    );
    // Somewhere else, delivered there.
    assert_eq!(
        check(&stream("other", TEXT, true, ""), "feat", TEXT),
        Err("the relay sent it to other, not feat and it was delivered there".to_string())
    );
    // Not the text it was given.
    assert_eq!(
        check(&stream("feat", "hi", true, ""), "feat", TEXT),
        Err("the relay didn't send your text exactly: what it sent arrived, changed".to_string())
    );
    // Whitespace at its ends doesn't count: the model drops or adds it.
    for sent in [
        format!("{TEXT}\n"),
        format!("  {TEXT}   "),
        format!("\n{TEXT}"),
    ] {
        assert_eq!(
            check(&stream("feat", &sent, true, ""), "feat", TEXT),
            Ok(())
        );
    }
    assert_eq!(
        check(
            &stream("feat", TEXT, true, ""),
            "feat",
            &format!("{TEXT} \n")
        ),
        Ok(())
    );
    // Anywhere else, it does; and so does what the old prompt's marker
    // made the model add.
    for sent in [
        TEXT.replace('\n', "\n\n"),
        TEXT.replace(' ', "  "),
        format!("{TEXT}\nMESSAGE-0b9e7f3c-1d2a-4c5b-8e6f-7a8b9c0d1e2f"),
    ] {
        assert_eq!(
            check(&stream("feat", &sent, true, ""), "feat", TEXT),
            Err(
                "the relay didn't send your text exactly: what it sent arrived, changed"
                    .to_string()
            ),
            "{sent:?}"
        );
    }
    // Changed, and failed: the failure says most.
    assert_eq!(
        check(
            &stream("feat", &format!("{TEXT}\n"), false, ""),
            "feat",
            TEXT
        ),
        Err("SendMessage failed".to_string())
    );
    // Changed, with no result.
    let unanswered: String = stream("feat", "hi", true, "")
        .lines()
        .filter(|l| !l.contains("tool_result"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        check(&unanswered, "feat", TEXT),
        Err("the relay didn't send your text exactly".to_string())
    );
}

#[test]
fn anything_but_one_answered_call_is_a_failure() {
    let s = stream("feat", TEXT, true, "");
    // No call at all: the model only talked.
    let talk = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Sent!"}]}}"#;
    assert_eq!(
        check(talk, "feat", TEXT),
        Err("the relay didn't send it (no SendMessage call)".to_string())
    );
    assert_eq!(
        check("", "feat", TEXT),
        Err("the relay didn't send it (no SendMessage call)".to_string())
    );
    // Two calls.
    let twice = format!("{s}\n{}", stream("other", TEXT, true, ""));
    assert_eq!(
        check(&twice, "feat", TEXT),
        Err("the relay made 2 SendMessage calls, not one (to feat, other)".to_string())
    );
    // A call with no result.
    let unanswered: String = s
        .lines()
        .filter(|l| !l.contains("tool_result"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        check(&unanswered, "feat", TEXT),
        Err("the relay's stream has no result for its SendMessage call".to_string())
    );
    // A result the tool marked an error, whatever it holds.
    let errored = s.replace(
        r#""type":"tool_result""#,
        r#""type":"tool_result","is_error":true"#,
    );
    assert!(check(&errored, "feat", TEXT).is_err());
    // A tool_use in the user's turn, or a result for another call, counts
    // for nothing.
    let other = s.replace("\"tool_use_id\":\"toolu_1\"", "\"tool_use_id\":\"toolu_2\"");
    assert!(check(&other, "feat", TEXT).is_err());
}

#[test]
fn a_string_result_is_read_too() {
    let s: Vec<String> = stream("feat", TEXT, true, "")
        .lines()
        .map(|l| {
            if l.contains("tool_result") {
                r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"{\"success\":true}"}]}}"#.to_string()
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(check(&s.join("\n"), "feat", TEXT), Ok(()));
}

fn ctx(t: &TempDir, cfg: &str) -> (Ctx, Arc<FakeSys>) {
    let p = t.path().join("c.json");
    std::fs::write(&p, cfg).unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    sys.set_env("YO_CONFIG", &p.to_string_lossy());
    (Ctx::load(sys.clone(), t.path()).unwrap(), sys)
}

fn to(name: &str, command: &str) -> RelayTo {
    RelayTo {
        name: name.into(),
        command: command.into(),
    }
}

#[test]
fn the_text_never_reaches_a_command_line() {
    let t = TempDir::new().unwrap();
    let (c, _sys) = ctx(&t, "{}");
    let text = "it's `$(rm -rf ~)`; done";
    let cmd = command(
        &c,
        &to("feat", "CLAUDE_CONFIG_DIR=/x my-claude --verbose"),
        text,
    );
    assert_eq!(cmd.program, "env");
    // The session's and tab's variables are dropped.
    for k in [
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "YO_SESSION_KEY",
        "ITERM_SESSION_ID",
    ] {
        assert!(
            cmd.args.windows(2).any(|w| w[0] == "-u" && w[1] == k),
            "{k}: {:?}",
            cmd.args
        );
    }
    let sh = cmd.args.iter().position(|a| a == "sh").unwrap();
    assert_eq!(cmd.args[sh + 1], "-c");
    let line = &cmd.args[sh + 2];
    assert_eq!(cmd.args.len(), sh + 3);
    // The session's command, as it's configured, then fixed words only.
    assert!(
        line.starts_with(
            "CLAUDE_CONFIG_DIR=/x my-claude --verbose -p --model haiku --tools SendMessage,ListAgents \
             --allowedTools SendMessage --strict-mcp-config --no-session-persistence --name yo-relay \
             --output-format stream-json --verbose --append-system-prompt '"
        ),
        "{line}"
    );
    assert!(!line.contains("feat") && !line.contains("rm -rf"), "{line}");
    assert_eq!(
        String::from_utf8(cmd.stdin.clone().unwrap()).unwrap(),
        format!("Session: feat\nMessage:\n{text}")
    );
    assert_eq!(cmd.cwd.as_deref(), Some(c.paths.state.as_path()));
    // It can't hold yo for longer than its deadline.
    assert_eq!(cmd.timeout, Some(DEADLINE));
}

#[test]
fn send_checks_the_stream() {
    let t = TempDir::new().unwrap();
    let (c, sys) = ctx(&t, "{}");
    let feat = to("feat", "claude");
    let cmd = command(&c, &feat, TEXT);
    let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
    sys.answer("env", &args, ok(&stream("feat", TEXT, true, "")));
    send(&c, &feat, TEXT).unwrap();
    assert_eq!(sys.calls().last().unwrap().stdin, cmd.stdin);

    sys.answer(
        "env",
        &args,
        ok(&stream("feat", TEXT, false, "not reachable")),
    );
    assert_eq!(
        send(&c, &feat, TEXT).unwrap_err().to_string(),
        "SendMessage failed: not reachable"
    );

    // claude itself failed: what it said goes with it.
    let mut out = failed(1);
    out.stderr = b"Not logged in \xc2\xb7 Please run /login\n".to_vec();
    sys.answer("env", &args, out);
    assert_eq!(
        send(&c, &feat, TEXT).unwrap_err().to_string(),
        "the relay didn't send it (no SendMessage call) (claude -p: Not logged in · Please run /login)"
    );

    // Stopped at its deadline: what it did until then decides. A delivery
    // its stream already shows has arrived.
    sys.answer("env", &args, timed_out(&stream("feat", TEXT, true, "")));
    send(&c, &feat, TEXT).unwrap();
    // A call with no result yet may or may not have arrived: not delivered,
    // and says it was stopped.
    let unanswered: String = stream("feat", TEXT, true, "")
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n");
    sys.answer("env", &args, timed_out(&unanswered));
    assert_eq!(
        send(&c, &feat, TEXT).unwrap_err().to_string(),
        "the relay (claude -p) was stopped after 60s, still running: the relay's stream has no result for its SendMessage call"
    );
    sys.answer("env", &args, timed_out(""));
    assert_eq!(
        send(&c, &feat, TEXT).unwrap_err().to_string(),
        "the relay (claude -p) was stopped after 60s, still running: the relay didn't send it (no SendMessage call)"
    );
}
