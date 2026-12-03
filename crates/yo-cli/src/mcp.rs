//! `yo mcp`: yo's commands as an MCP server's tools, over stdin and
//! stdout, for a harness to start and call. A session coordinating others
//! calls these rather than running `yo` in a shell: a brief is a JSON
//! string rather than a quoted argument, `sessions` is data rather than a
//! table, and the harness's own permissions apply to each tool.
//!
//! Hand-written and synchronous, as yo-core's WebSocket client is: one
//! JSON-RPC message per line, and only what a tools-only server needs
//! (`initialize`, `ping`, `tools/list`, `tools/call`). Each call loads the
//! config and ledger afresh, since the server lives as long as its
//! session, and goes through the yo API in process (`yo-local`), as the
//! TUI's requests do, so it can't do anything the CLI can't.
//!
//! It never answers a permission prompt: there's no tool for it, since a
//! session could otherwise approve its own.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use yo_core::Ctx;
use yo_core::sys::Sys;
use yo_proto::{Api, Down, Filter, Start};

use crate::cli::VERSION;

/// The protocol revisions it speaks, newest first. Tools, text content
/// and tool annotations read the same in each; a client asking for another
/// is answered with the newest, and decides for itself whether to go on.
const REVISIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What the model is told about the server as a whole.
const INSTRUCTIONS: &str = "yo starts and coordinates coding-agent sessions (Claude Code, \
Codex), each in its own git worktree and terminal tab. Use these tools rather than running \
`yo` in a shell. To have a session you start report back to you, pass your own session's name \
as `from` to start. Permission prompts are answered only by a person, never through yo.";

/// Serves requests read from `input` until it ends, writing responses to
/// `out`. Only a failure to write ends it early.
pub fn serve(
    sys: Arc<dyn Sys>,
    cwd: &Path,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    let mut server = Server {
        sys,
        cwd: cwd.to_path_buf(),
    };
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = server.handle(&line) {
            out.write_all(reply.to_string().as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
}

struct Server {
    sys: Arc<dyn Sys>,
    cwd: PathBuf,
}

// JSON-RPC's error codes.
const PARSE: i64 = -32700;
const INVALID: i64 = -32600;
const NO_METHOD: i64 = -32601;
const BAD_PARAMS: i64 = -32602;

impl Server {
    /// The response to one message: `None` for a notification (or a
    /// response, which it never asked for).
    fn handle(&mut self, line: &str) -> Option<Value> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return Some(error(Value::Null, PARSE, &e.to_string())),
        };
        let Some(obj) = msg.as_object() else {
            return Some(error(Value::Null, INVALID, "not a JSON-RPC message"));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return id.map(|id| error(id, INVALID, "no method"));
        };
        // A notification (`notifications/initialized`, a cancellation) needs
        // no answer: every call finishes before the next is read.
        let id = id?;
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        Some(match method {
            "initialize" => ok(id, initialize(&params)),
            "ping" => ok(id, json!({})),
            "tools/list" => ok(id, json!({ "tools": tools() })),
            "tools/call" => match serde_json::from_value::<Call>(params) {
                Ok(c) => ok(id, self.call(&c.name, c.arguments)),
                Err(e) => error(id, BAD_PARAMS, &e.to_string()),
            },
            _ => error(id, NO_METHOD, &format!("no method {method}")),
        })
    }

    /// A tool's result: its output as JSON text, or what went wrong as an
    /// error result, which the model sees (rather than a protocol error,
    /// which it doesn't).
    fn call(&mut self, name: &str, args: Value) -> Value {
        let text = |t: String, is_error: bool| json!({ "content": [{ "type": "text", "text": t }], "isError": is_error });
        match self.tool(name, args) {
            Ok(v) => text(serde_json::to_string_pretty(&v).unwrap_or_default(), false),
            Err(e) => text(e, true),
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        // Arguments omitted read as none given.
        let args = if args.is_null() { json!({}) } else { args };
        let ctx = Ctx::load(self.sys.clone(), &self.cwd).map_err(|e| e.to_string())?;
        if name == "messages" {
            let a: MessagesArgs = parse(args)?;
            ctx.learn_ids();
            let sel = yo_core::messages::Select {
                session: a.session,
                from: a.from,
            };
            let list = yo_core::messages::list(&ctx, &sel);
            return Ok(json!({ "messages": list }));
        }
        let key = |s: String| key_of(&ctx, s);
        let args = match name {
            "send" | "down" => {
                let mut args = args;
                if let Some(v) = args.get_mut("session")
                    && let Some(s) = v.as_str()
                {
                    *v = Value::String(key(s.to_string()));
                }
                args
            }
            _ => args,
        };
        let runners = crate::run::runners(&ctx);
        let mut api = yo_local::Local::new(ctx, runners, self.cwd.clone());
        on_api(&mut api, name, args)
    }
}

/// A tool that goes through the yo API, called with its arguments.
fn on_api(api: &mut dyn Api, name: &str, args: Value) -> Result<Value, String> {
    let done = |d: yo_proto::Done| json!({ "notes": d.notes });
    match name {
        "sessions" => {
            let a: SessionsArgs = parse(args)?;
            let filter = Filter {
                needs_me: a.needs_me,
                repo: a.repo,
                harness: a.harness,
                from: a.from,
            };
            let l = api.sessions(&filter).map_err(|e| e.0)?;
            Ok(json!({ "sessions": l.rows, "now": l.now }))
        }
        "start" => {
            let a: StartArgs = parse(args)?;
            let start = Start {
                repo: a.repo,
                profile: a.profile,
                harness: a.harness,
                model: a.model,
                background: a.background,
                title: a.title,
                input: a.name,
                brief: a.brief,
                from: a.from,
            };
            api.start(&start).map(done).map_err(|e| e.0)
        }
        "send" => {
            let a: SendArgs = parse(args)?;
            api.send(&a.session, &a.text).map(done).map_err(|e| e.0)
        }
        "down" => {
            let a: DownArgs = parse(args)?;
            let mut down = Down {
                key: a.session,
                children: a.children,
                only: None,
            };
            // The harness asked the person before this call, with its
            // arguments; what's torn down is what the preview finds, and
            // nothing if it finds nothing to do.
            let preview = api.down_preview(&down).map_err(|e| e.0)?;
            if !preview.go {
                return Err(preview.lines.join("\n"));
            }
            if down.children {
                down.only = Some(preview.keys.clone());
            }
            let d = api.down(&down).map_err(|e| e.0)?;
            Ok(json!({ "plan": preview.lines, "notes": d.notes }))
        }
        _ => Err(format!("no tool {name}")),
    }
}

/// The ledger key `s` names: itself when it's a key, else the one
/// session whose name or id it is. Left as it is otherwise, for the API to
/// refuse.
fn key_of(ctx: &Ctx, s: String) -> String {
    let all = ctx.ledger().all();
    if all.iter().any(|e| e.key.0 == s) {
        return s;
    }
    let mut named = all
        .iter()
        .filter(|e| e.record.name.as_deref() == Some(&s) || e.record.id() == Some(&s));
    match (named.next(), named.next()) {
        (Some(e), None) => e.key.0.clone(),
        _ => s,
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| format!("bad arguments: {e}"))
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The client's revision when it's one this server speaks, else the
/// newest it does.
fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let revision = asked
        .filter(|a| REVISIONS.contains(a))
        .unwrap_or(REVISIONS[0]);
    json!({
        "protocolVersion": revision,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "yo", "version": VERSION },
        "instructions": INSTRUCTIONS,
    })
}

#[derive(Deserialize)]
struct Call {
    name: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SessionsArgs {
    #[serde(default)]
    needs_me: bool,
    repo: Option<String>,
    harness: Option<String>,
    from: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessagesArgs {
    session: Option<String>,
    from: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartArgs {
    brief: String,
    name: Option<String>,
    repo: Option<String>,
    profile: Option<String>,
    harness: Option<String>,
    model: Option<String>,
    title: Option<String>,
    #[serde(default)]
    background: bool,
    from: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendArgs {
    session: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DownArgs {
    session: String,
    #[serde(default)]
    children: bool,
}

/// The tools, as `tools/list` gives them. The annotations are hints for
/// the harness's permissions: the two that only read are marked so.
fn tools() -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let b = |d: &str| json!({ "type": "boolean", "description": d });
    json!([
        {
            "name": "sessions",
            "title": "List yo sessions",
            "description": "The sessions in yo's ledger, as `yo sessions` lists them, those that \
                need a person first: each one's key (what the other tools take as `session`), \
                state, name, title, repo, harness, branch, PR, latest activity, and the session \
                it reports back to.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "needsMe": b("Only those waiting on a person."),
                    "repo": s("Only this repo's (its key in yo's config)."),
                    "harness": s("Only this harness's: claude or codex."),
                    "from": s("Only those started to report back to this session (its name or id)."),
                },
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "messages",
            "title": "List messages between sessions",
            "description": "Messages between sessions, oldest first, as `yo messages` lists them: \
                who sent each to whom, how, and whether yo could confirm who sent it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": s("Only the messages to or from this session."),
                    "from": s("Only the messages to or from this session and the sessions it started."),
                },
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "start",
            "title": "Start a yo session",
            "description": "Starts a new session, as `yo [flags] NAME 'brief'` does: a worktree \
                and branch for NAME (or an issue's or PR's), and the harness in a new tab, or in \
                the background, with the brief as its first message. With no repo or profile, \
                the repo is the one this session runs in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "brief": s("Its first message: what it's to do."),
                    "name": s("The session's name (its branch), or a GitHub issue's or PR's URL. None: an unnamed session."),
                    "repo": s("The repo, by its key in yo's config."),
                    "profile": s("The profile, by its name in yo's config."),
                    "harness": s("claude or codex. None: what yo's config says."),
                    "model": s("The model for the session."),
                    "title": s("Its tab's title."),
                    "background": b("Run it in the background (Claude only), rather than in a tab."),
                    "from": s("The session it reports back to when it's done or stuck: usually your own session's name."),
                },
                "required": ["brief"],
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "send",
            "title": "Send a message to a yo session",
            "description": "Sends a message to a session, as `yo NAME --no-focus 'text'` does: \
                typed into it if it's running, else it's resumed with the message as its next \
                prompt.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": s("The session: its key, name or id."),
                    "text": s("The message."),
                },
                "required": ["session", "text"],
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "down",
            "title": "Tear down a yo session",
            "description": "Tears down a session, as `yo down NAME --yes` does: ends it, closes \
                its tab, removes its worktree (keeping its branch) and forgets it. Refused for a \
                session still working, or with uncommitted work. With children, tears down the \
                sessions it started instead, skipping those. Returns what it did.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session": s("The session: its key, name or id."),
                    "children": b("Tear down the sessions it started, rather than it."),
                },
                "required": ["session"],
                "additionalProperties": false,
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
        },
    ])
}

#[cfg(test)]
mod tests;
