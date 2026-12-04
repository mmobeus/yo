//! The Claude Code harness.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    Argv, Bundle, Bundled, BundledKind, Capabilities, GlobalSettings, Harness, IdPolicy,
    LiveSession, LiveStatus, MCP_ARGS, McpServer, PrepareAsk, Prepared, Relay, SessionSpec,
    single_quote, valid_session_id,
};
use crate::events::{Dir, EventKind, Via};
use crate::ledger::HookEvent;
use crate::ojson::OValue;
use crate::paths::Paths;
use crate::plan::Action;
use crate::registry::{Registry, Repo};
use crate::sys::Sys;
use crate::{Ctx, Error, Result};

pub mod background;
pub mod relay;

/// Its name, in config and the ledger.
pub const NAME: &str = "claude";

#[derive(Debug, Default)]
pub struct Claude;

// What `yo setup` installs: the repo's `claude/` directory, built in.
const SETTINGS: &str = include_str!("../../../../claude/settings.json");
const STATUSLINE: &str = include_str!("../../../../claude/statusline.sh");
const SKILLS: &[(&str, &str)] = &[
    (
        "claude/skills/yo-adopt",
        include_str!("../../../../claude/skills/yo-adopt/SKILL.md"),
    ),
    (
        "claude/skills/yo-down",
        include_str!("../../../../claude/skills/yo-down/SKILL.md"),
    ),
    (
        "claude/skills/yo-title",
        include_str!("../../../../claude/skills/yo-title/SKILL.md"),
    ),
];

impl Harness for Claude {
    fn name(&self) -> &str {
        NAME
    }

    fn default_command(&self) -> &str {
        "claude --permission-mode auto"
    }

    fn config_vars(&self) -> &[&str] {
        &["CLAUDE_CONFIG_DIR"]
    }

    /// Its older setting, `claude` (a profile's, then `YO_CLAUDE_CMD` or
    /// `defaults.claude`), beats `harnesses.claude.command`.
    fn command(&self, reg: &Registry, repo: Option<&Repo>, picked: Option<&str>) -> String {
        let own = reg
            .profile_of(repo, picked)
            .and_then(|p| p.claude.clone())
            .or_else(|| reg.defaults.claude.clone());
        reg.command(NAME, own, self.default_command())
    }

    /// yo picks it, and passes it as `--session-id`.
    fn ids(&self) -> IdPolicy {
        IdPolicy::Picked
    }

    /// Claude Code sets `CLAUDECODE` for the commands it runs.
    fn inside(&self, sys: &dyn Sys) -> bool {
        sys.env_nonempty("CLAUDECODE").is_some() || self.own_session(sys).is_some()
    }

    fn persona_dir(&self) -> Option<&'static str> {
        Some(".claude/agents")
    }

    /// With `SendMessage`, by its Claude name.
    fn report_back(&self, to: &str) -> String {
        format!(
            "When you finish, or get blocked on something only a person can decide, report back to the Claude session named \"{to}\" with SendMessage: a few lines on the outcome and where the work is (branch, PR, files). Do the work in this session; don't hand it back."
        )
    }

    /// By Remote Control, if it has a name there, or with `SendMessage`.
    fn reach_hint(&self, remote_control: Option<&str>) -> Option<String> {
        let rc = remote_control
            .map(|r| format!("by Remote Control as {r}, or "))
            .unwrap_or_default();
        Some(format!("{rc}with SendMessage from another session"))
    }

    /// A `claude -p` that sends with `SendMessage` (`relay`).
    fn relay(&self) -> Option<&dyn Relay> {
        Some(&relay::ClaudeRelay)
    }

    /// `claude --bg`, `attach` and `stop`.
    fn background(&self) -> Option<&dyn super::Background> {
        Some(&background::ClaudeBackground)
    }

    /// A background session's commands get `CLAUDE_JOB_DIR`, and the
    /// environment its supervisor was started with.
    fn in_background(&self, sys: &dyn Sys) -> bool {
        sys.env_nonempty("CLAUDE_JOB_DIR").is_some()
    }

    /// Interactive sessions from `~/.claude/sessions/<pid>.json` whose
    /// process is alive and is still `claude` (a pid can be reused after a
    /// reboot): interactive ones, and background ones (`kind: "bg"`, with
    /// their job id). Other kinds (`claude -p`) are left out.
    fn live(&self, sys: &dyn Sys) -> Vec<LiveSession> {
        let dir = sys.home().join(".claude/sessions");
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in entries.filter_map(|e| e.ok()) {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(d) = fs::read_to_string(&path)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            else {
                continue;
            };
            let Some(s) = session(&d) else { continue };
            if super::runs(sys, s.pid, NAME) {
                out.push(s);
            }
        }
        out.sort_by_key(|s| s.pid);
        out
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            settings_layer: true,
            memory: true,
            personas: true,
            ledger_hooks: true,
            remote_control: true,
            models: true,
            says_waiting: true,
            logs_prompts: true,
        }
    }

    /// `<command> [--model M] [--agent A] [--append-system-prompt P]
    /// --name NAME --session-id ID [MESSAGE]`. The codename goes at the end
    /// of the first message, or into the system prompt when the message is a
    /// slash command (whose arguments it would otherwise join).
    fn tui_command(&self, s: &SessionSpec) -> Argv {
        let (message, sysprompt) = first_message(s.first_message.as_deref(), &s.codename);
        let mut args = Vec::new();
        let mut flag = |f: &str, v: &Option<String>| {
            if let Some(v) = v {
                args.push(f.to_string());
                args.push(v.clone());
            }
        };
        flag(
            "--settings",
            &s.settings
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        );
        flag("--model", &s.model);
        flag("--agent", &s.persona);
        flag("--append-system-prompt", &sysprompt);
        // A Remote Control name is the session's name too: otherwise Claude
        // derives one from the directory, and that's what ListAgents,
        // SendMessage and a worker's --from see.
        flag(
            "--name",
            &Some(s.remote_control.clone().unwrap_or_else(|| s.name.clone())),
        );
        flag("--remote-control", &s.remote_control);
        flag("--session-id", &s.id);
        args.extend(message);
        Argv {
            env: Vec::new(),
            command: s.command.clone(),
            args,
        }
    }

    /// Its session file (`~/.claude/sessions/<pid>.json`, live or not),
    /// else the first `cwd` in its transcript (`~/.claude/projects/*/<id>.jsonl`).
    fn session_cwd(&self, sys: &dyn Sys, id: &str) -> Option<PathBuf> {
        if !valid_session_id(id) {
            return None;
        }
        let home = sys.home();
        let files = |dir: PathBuf| -> Vec<PathBuf> {
            fs::read_dir(dir)
                .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
                .unwrap_or_default()
        };
        for f in files(home.join(".claude/sessions")) {
            let Some(d) = fs::read_to_string(&f)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            else {
                continue;
            };
            if d.get("sessionId").and_then(Value::as_str) == Some(id)
                && let Some(c) = d
                    .get("cwd")
                    .and_then(Value::as_str)
                    .filter(|c| !c.is_empty())
            {
                return Some(PathBuf::from(c));
            }
        }
        for proj in files(home.join(".claude/projects")) {
            let t = proj.join(format!("{id}.jsonl"));
            let Ok(text) = fs::read_to_string(&t) else {
                continue;
            };
            for line in text.lines() {
                if let Some(c) = serde_json::from_str::<Value>(line)
                    .ok()
                    .and_then(|v| v.get("cwd").and_then(Value::as_str).map(str::to_string))
                    .filter(|c| !c.is_empty())
                {
                    return Some(PathBuf::from(c));
                }
            }
        }
        None
    }

    /// `<command> [--settings F] [--model M] [--agent A] --name NAME
    /// [--remote-control NAME] --resume ID [MESSAGE]`. The agent and Remote
    /// Control name come from the ledger: nothing says `claude --resume`
    /// restores either on its own.
    fn resume_command(&self, id: &str, s: &SessionSpec) -> Argv {
        let mut args = Vec::new();
        let mut flag = |f: &str, v: Option<String>| {
            if let Some(v) = v {
                args.push(f.to_string());
                args.push(v);
            }
        };
        flag(
            "--settings",
            s.settings
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
        );
        flag("--model", s.model.clone());
        flag("--agent", s.persona.clone());
        let name = s.remote_control.clone().unwrap_or_else(|| s.name.clone());
        flag("--name", Some(name));
        flag("--remote-control", s.remote_control.clone());
        flag("--resume", Some(id.to_string()));
        args.extend(s.first_message.clone().filter(|m| !m.is_empty()));
        Argv {
            env: Vec::new(),
            command: s.command.clone(),
            args,
        }
    }

    /// The settings layer (yo's base layer, the profile's settings, the
    /// ledger hooks, the memory directory), the memory directory itself, and
    /// for a trusted worktree: trust in `~/.claude.json` and the clone's
    /// `.claude/settings.local.json` with the repo's MCP servers.
    fn prepare(&self, ctx: &Ctx, p: &PrepareAsk<'_>) -> Result<Prepared> {
        let reg = &ctx.registry;
        let mut out = Prepared::default();
        if let Some(clone) = p.trusted_clone {
            out.actions
                .push(Action::Prepare(super::Prep::Claude(Prep::Trust {
                    worktree: p.dir.to_path_buf(),
                    clone: clone.to_path_buf(),
                })));
            out.actions
                .push(Action::Prepare(super::Prep::Claude(Prep::LocalSettings {
                    worktree: p.dir.to_path_buf(),
                    clone: clone.to_path_buf(),
                    mcp: p.repo.map(|r| r.mcp.clone()).unwrap_or_default(),
                })));
        }

        let memory = reg.memory_dir(p.repo, p.picked);
        if let Some(m) = &memory {
            out.actions.push(Action::MakeDir {
                path: m.clone(),
                what: "memory".into(),
            });
        }
        let profile = reg.profile_of(p.repo, p.picked);
        let extra = profile.and_then(|pr| pr.settings.clone());
        if let (Some(f), Some(pr)) = (&extra, profile)
            && !f.is_file()
        {
            return Err(Error::Refused(format!(
                "profile '{}': no settings file at {}",
                pr.name,
                f.display()
            )));
        }
        let base = reg
            .defaults
            .settings
            .clone()
            .or_else(|| {
                ctx.paths
                    .config
                    .parent()
                    .map(|d| d.join("claude-settings.json"))
            })
            .filter(|f| f.is_file());
        let contents = settings_layer(
            &[base.as_deref(), extra.as_deref()],
            &ctx.sys.exe(),
            memory.as_deref(),
        )?;
        let name = match profile {
            Some(pr) if pr.name != p.label => format!("{}.{}", pr.name, p.label),
            _ => p.label.to_string(),
        };
        let path = ctx.paths.settings().join(format!("{name}.json"));
        out.actions.push(Action::WriteFile {
            path: path.clone(),
            contents,
        });
        out.settings = Some(path);
        Ok(out)
    }

    /// The settings layer and the statusline it names, beside yo's config
    /// (nothing of Claude's own is replaced); the skills in
    /// `~/.claude/skills`, where Claude finds personal skills, each its own
    /// directory. `--merge-settings` merges the layer into
    /// `~/.claude/settings.json`.
    fn bundle(&self, sys: &dyn Sys, paths: &Paths) -> Bundle {
        let claude = sys.home().join(".claude");
        let mut items = vec![
            Bundled {
                rel: "claude/settings.json",
                dest: paths.config_dir.join("claude-settings.json"),
                kind: BundledKind::File {
                    text: SETTINGS,
                    exec: false,
                },
            },
            Bundled {
                rel: "claude/statusline.sh",
                dest: paths.config_dir.join("statusline.sh"),
                kind: BundledKind::File {
                    text: STATUSLINE,
                    exec: true,
                },
            },
        ];
        for (rel, text) in SKILLS {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            items.push(Bundled {
                rel,
                dest: claude.join("skills").join(name),
                kind: BundledKind::Dir(vec![("SKILL.md", text)]),
            });
        }
        Bundle {
            items,
            global: Some(GlobalSettings {
                path: claude.join("settings.json"),
                layer: SETTINGS,
            }),
        }
    }

    /// `mcpServers.yo` in `~/.claude.json`: a user-scope server, for every
    /// project.
    fn mcp_server(&self, sys: &dyn Sys) -> Option<McpServer> {
        let path = sys.home().join(".claude.json");
        let v = match fs::read_to_string(&path) {
            Ok(t) => OValue::parse(&t)
                .ok()
                .filter(|v| matches!(v, OValue::Object(_))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(OValue::object()),
            // There but unreadable: not a file to rewrite.
            Err(_) => None,
        };
        let exe = sys.exe().to_string_lossy().into_owned();
        let found = v
            .as_ref()
            .and_then(|v| v.get("mcpServers"))
            .and_then(|m| m.get("yo"));
        Some(McpServer {
            installed: found.is_some(),
            current: found.is_some_and(|f| ours(f) && f.get("command") == Some(&s(&exe))),
            with: v.as_ref().and_then(|v| with_mcp(v, &exe)),
            without: v.as_ref().and_then(without_mcp),
            path,
        })
    }

    /// Claude Code sets `CLAUDE_CODE_SESSION_ID` for the commands it runs.
    fn own_session(&self, sys: &dyn Sys) -> Option<String> {
        sys.env_nonempty("CLAUDE_CODE_SESSION_ID")
            .filter(|id| valid_session_id(id))
    }

    /// `SessionStart` and `SessionEnd` payloads (a missing event name is a
    /// start, as bash takes it). Only `/exit` and ctrl-d
    /// (`prompt_input_exit`) end a session deliberately; a closed tab
    /// reports `other`, and a crash reports nothing.
    fn hook_event(&self, payload: &str) -> Option<HookEvent> {
        let d: Value = serde_json::from_str(payload).ok()?;
        let s = |k: &str| d.get(k).and_then(Value::as_str);
        let id = s("session_id").filter(|s| valid_session_id(s))?.to_string();
        let cwd = PathBuf::from(s("cwd").unwrap_or(""));
        match s("hook_event_name").unwrap_or("SessionStart") {
            "SessionEnd" => Some(HookEvent::End {
                id,
                cwd,
                deliberate: s("reason") == Some("prompt_input_exit"),
            }),
            "SessionStart" => Some(HookEvent::Start { id, cwd }),
            _ => None,
        }
    }

    fn permission_request(&self, payload: &str) -> Option<super::Permission> {
        super::permission_payload(payload)
    }

    /// Always: Claude keeps its own prompt live while the hook runs, in a
    /// tab and in the background, and whichever answers first wins (tried
    /// with 2.1.335 and 2.1.336).
    fn waits_for_app(&self, _rec: &crate::ledger::Record) -> bool {
        true
    }

    fn prompt_beside_hook(&self) -> bool {
        true
    }

    /// Every hook yo's settings layer adds. A subagent's tool calls aren't
    /// the session's focus, and of the notifications only those asking for
    /// a person count (not the "still idle" one).
    fn log_event(&self, payload: &str) -> Option<(String, EventKind)> {
        let d: Value = serde_json::from_str(payload).ok()?;
        let s = |k: &str| d.get(k).and_then(Value::as_str);
        let text = |k: &str| s(k).unwrap_or("").to_string();
        let id = s("session_id").filter(|s| valid_session_id(s))?.to_string();
        let kind = match s("hook_event_name")? {
            "SessionStart" => EventKind::SessionStart {
                cwd: PathBuf::from(text("cwd")),
                source: text("source"),
            },
            "SessionEnd" => EventKind::SessionEnd {
                reason: text("reason"),
            },
            // Claude Code puts its own news of a finished background task
            // through this hook too: nobody's prompt.
            "UserPromptSubmit" if !text("prompt").starts_with("<task-notification>") => {
                match envelope(&text("prompt")) {
                    Some((from, body)) => EventKind::Message {
                        dir: Dir::Received,
                        from,
                        to: text("session_title"),
                        text: body,
                        via: Via::Peer,
                        ok: true,
                    },
                    None => EventKind::Prompt {
                        text: text("prompt"),
                    },
                }
            }
            "PostToolUse" if s("tool_name") == Some("SendMessage") && sent(&d).is_some() => {
                sent(&d)?
            }
            "PostToolUse" if d.get("agent_id").is_none() => EventKind::ToolUsed {
                tool: s("tool_name")?.to_string(),
                summary: tool_summary(&d["tool_input"], s("cwd").unwrap_or("")),
            },
            "Notification" => match s("notification_type")? {
                why @ ("permission_prompt"
                | "elicitation_dialog"
                | "elicitation_url_dialog"
                | "agent_needs_input") => EventKind::NeedsInput {
                    why: why.to_string(),
                },
                _ => return None,
            },
            "Stop" => EventKind::Idle,
            _ => return None,
        };
        Some((id, kind))
    }

    /// The status line's `cost.total_cost_usd` and
    /// `context_window.used_percentage`, either of which can be missing or
    /// null (before the first response).
    fn usage_event(&self, payload: &str) -> Option<(String, EventKind)> {
        let d: Value = serde_json::from_str(payload).ok()?;
        let id = d["session_id"].as_str().filter(|s| valid_session_id(s))?;
        let number = |v: &Value| v.as_f64().filter(|n| n.is_finite() && *n >= 0.0);
        let cost_usd = number(&d["cost"]["total_cost_usd"]);
        let context_pct = number(&d["context_window"]["used_percentage"]).map(|n| n as f32);
        if cost_usd.is_none() && context_pct.is_none() {
            return None;
        }
        Some((
            id.to_string(),
            EventKind::Usage {
                cost_usd,
                context_pct,
            },
        ))
    }
}

/// The opening of the envelope a message from another session arrives in
/// as a prompt (`<cross-session-message from="uds:…" from-name="tx"
/// from-mode="prompting">`, then the text, then the closing tag).
const ENVELOPE: &str = "<cross-session-message ";
const ENVELOPE_END: &str = "</cross-session-message>";

/// A prompt that's another session's message: the name it claims to be
/// from, and its text. Its format isn't documented, so only one that's
/// exactly one envelope with a sender's name is taken for a message; any
/// other prompt is a prompt. Anyone can type the same envelope, so the name
/// is only a claim ([`crate::messages`]).
fn envelope(prompt: &str) -> Option<(String, String)> {
    let rest = prompt.strip_prefix(ENVELOPE)?;
    let (open, rest) = rest.split_once('>')?;
    let body = rest.strip_suffix(ENVELOPE_END)?;
    if open.contains('\n') || body.contains(ENVELOPE_END) || body.contains(ENVELOPE.trim_end()) {
        return None;
    }
    let from = open
        .split_once("from-name=\"")?
        .1
        .split_once('"')?
        .0
        .to_string();
    if from.is_empty() || open.split("from-name=").count() != 2 {
        return None;
    }
    let body = body.strip_prefix('\n').unwrap_or(body);
    let body = body.strip_suffix('\n').unwrap_or(body);
    Some((from, body.to_string()))
}

/// `SendMessage`'s call as a sent message, when it was one between
/// sessions: delivered to one (its response has the `msg_id` a delivery
/// gets), or not delivered at all. The same tool also messages the
/// session's own subagents and teammates (it says it resumed one, with no
/// `msg_id`): that's not a message between sessions, so it stays a tool
/// call.
fn sent(d: &Value) -> Option<EventKind> {
    let input = &d["tool_input"];
    let response = &d["tool_response"];
    let ok = response["success"].as_bool()?;
    if ok && response.get("msg_id").is_none() {
        return None;
    }
    Some(EventKind::Message {
        dir: Dir::Sent,
        from: String::new(),
        to: input["to"].as_str()?.to_string(),
        text: input["message"].as_str().unwrap_or("").to_string(),
        via: Via::Peer,
        ok,
    })
}

/// What a tool call is about, from its input: its own description where it
/// has one (it says more, and holds fewer secrets, than a command), else
/// the command, file, pattern or address it was given. A path inside `cwd`
/// is given from there, so what's cut to fit isn't the file's name.
fn tool_summary(input: &Value, cwd: &str) -> String {
    let what = [
        "description",
        "command",
        "file_path",
        "notebook_path",
        "path",
        "pattern",
        "url",
        "query",
        "skill",
    ]
    .iter()
    .find_map(|k| input.get(k).and_then(Value::as_str))
    .unwrap_or("");
    Path::new(what)
        .strip_prefix(cwd)
        .ok()
        .filter(|rest| !cwd.is_empty() && !rest.as_os_str().is_empty())
        .map_or_else(
            || what.to_string(),
            |rest| rest.to_string_lossy().into_owned(),
        )
}

/// One session file, if it's an interactive or background session with an
/// id and a pid.
/// A step of Claude's setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prep {
    /// Marks a new worktree trusted in `~/.claude.json`, with the main
    /// clone's approval of external `CLAUDE.md` includes, so it adds no
    /// prompt of its own.
    Trust { worktree: PathBuf, clone: PathBuf },
    /// The clone's `.claude/settings.local.json` (gitignored, so not in a
    /// fresh checkout), where MCP approvals live, with the repo's `mcp`
    /// servers added to `enabledMcpjsonServers`.
    LocalSettings {
        worktree: PathBuf,
        clone: PathBuf,
        mcp: Vec<String>,
    },
}

impl Prep {
    pub fn run(&self, sys: &dyn Sys) -> Result<()> {
        match self {
            Prep::Trust { worktree, clone } => {
                trust(&sys.home().join(".claude.json"), worktree, clone)
            }
            Prep::LocalSettings {
                worktree,
                clone,
                mcp,
            } => local_settings(worktree, clone, mcp),
        }
    }

    /// The step, for a dry run.
    pub fn planned(&self) -> &'static str {
        match self {
            Prep::Trust { .. } => "pre-trust the worktree in ~/.claude.json",
            Prep::LocalSettings { .. } => {
                "copy .claude/settings.local.json, with the repo's MCP servers approved"
            }
        }
    }

    /// The step, as it runs.
    pub fn doing(&self) -> &'static str {
        match self {
            Prep::Trust { .. } => "pre-trusting worktree in ~/.claude.json",
            Prep::LocalSettings { .. } => {
                "settings.local.json in place (MCP approvals: base clone + per-repo allow-list)"
            }
        }
    }

    pub fn failed(&self) -> &'static str {
        match self {
            Prep::Trust { .. } => {
                "trust-seed skipped (couldn't update ~/.claude.json; Claude will prompt)"
            }
            Prep::LocalSettings { .. } => {
                "couldn't write .claude/settings.local.json (Claude may prompt for MCP servers)"
            }
        }
    }
}

fn read_json(path: &Path) -> Result<Option<OValue>> {
    match fs::read_to_string(path) {
        Ok(t) => OValue::parse(&t)
            .map(Some)
            .map_err(|e| Error::Failed(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path, e)),
    }
}

fn s(v: &str) -> OValue {
    OValue::String(v.to_string())
}

/// Whether the server `v` is yo's (`<some yo> mcp`), not someone else's
/// named `yo`.
fn ours(v: &OValue) -> bool {
    let args: Vec<OValue> = MCP_ARGS.iter().map(|a| s(a)).collect();
    v.get("args").and_then(OValue::as_array) == Some(&args)
}

/// `~/.claude.json` with yo's server running `exe`, the rest as it was.
/// `None` when a server of someone else's has the name.
fn with_mcp(v: &OValue, exe: &str) -> Option<String> {
    let mut d = v.clone();
    let servers = d.entry_object("mcpServers")?;
    if servers.get("yo").is_some_and(|f| !ours(f)) {
        return None;
    }
    servers.insert(
        "yo",
        OValue::Object(vec![
            ("type".into(), s("stdio")),
            ("command".into(), s(exe)),
            (
                "args".into(),
                OValue::Array(MCP_ARGS.iter().map(|a| s(a)).collect()),
            ),
            ("env".into(), OValue::object()),
        ]),
    );
    // Claude writes it with no final newline.
    Some(d.to_pretty().trim_end().to_string())
}

/// `~/.claude.json` without yo's server. `None` when it has none.
fn without_mcp(v: &OValue) -> Option<String> {
    let mut d = v.clone();
    let servers = d.get_mut("mcpServers")?;
    if !servers.get("yo").is_some_and(ours) {
        return None;
    }
    servers.remove("yo");
    Some(d.to_pretty().trim_end().to_string())
}

fn trust(claude_json: &Path, worktree: &Path, clone: &Path) -> Result<()> {
    let bad = || {
        Error::Failed(format!(
            "{}: not the shape Claude writes",
            claude_json.display()
        ))
    };
    let mut d = read_json(claude_json)?.unwrap_or_else(OValue::object);
    let projects = d.entry_object("projects").ok_or_else(bad)?;
    let base = projects.get(&clone.to_string_lossy()).cloned();
    let ent = projects
        .entry_object(&worktree.to_string_lossy())
        .ok_or_else(bad)?;
    for k in [
        "hasClaudeMdExternalIncludesApproved",
        "hasClaudeMdExternalIncludesWarningShown",
    ] {
        if let Some(v) = base.as_ref().and_then(|b| b.get(k))
            && ent.get(k).is_none()
        {
            ent.insert(k, v.clone());
        }
    }
    ent.insert("hasTrustDialogAccepted", OValue::Bool(true));
    // json.dump wrote no final newline here.
    let text = d.to_pretty();
    crate::write_atomic(claude_json, text.trim_end().as_bytes())
}

fn local_settings(worktree: &Path, clone: &Path, mcp: &[String]) -> Result<()> {
    let rel = ".claude/settings.local.json";
    let (src, dst) = (clone.join(rel), worktree.join(rel));
    let dir = worktree.join(".claude");
    fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
    if src.is_file() {
        fs::copy(&src, &dst).map_err(|e| Error::io(&dst, e))?;
    }
    // A file that isn't valid JSON is started over, as bash did.
    let mut d = read_json(&dst)
        .ok()
        .flatten()
        .filter(|v| matches!(v, OValue::Object(_)))
        .unwrap_or_else(OValue::object);
    let have: Vec<OValue> = d
        .get("enabledMcpjsonServers")
        .and_then(OValue::as_array)
        .cloned()
        .unwrap_or_default();
    let mut merged = have.clone();
    for m in mcp {
        if !merged.contains(&s(m)) {
            merged.push(s(m));
        }
    }
    if merged != have {
        d.insert("enabledMcpjsonServers", OValue::Array(merged));
        crate::write_atomic(&dst, d.to_pretty().as_bytes())?;
    }
    Ok(())
}

/// A session's settings layer: each of `layers` that's given, merged in
/// order (objects key by key, lists appended to without repeats, anything
/// else replaced), then yo's hooks running `yo _hook`, `YO_BIN` (this yo,
/// for the status line to hand usage to), then the memory directory. The
/// ledger's hooks (`SessionStart`, `SessionEnd`) are waited for; those that
/// only feed the event log run beside the session.
pub fn settings_layer(
    layers: &[Option<&Path>],
    yo: &Path,
    memory: Option<&Path>,
) -> Result<String> {
    let yo = yo.to_string_lossy();
    let hook = format!("{} _hook", single_quote(&yo));
    let mut d = OValue::object();
    for path in layers.iter().flatten() {
        let v = read_json(path)?
            .ok_or_else(|| Error::Failed(format!("{}: missing", path.display())))?;
        merge(&mut d, v);
    }
    let entry = |event: &str, beside: bool| {
        let mut command = vec![("type".into(), s("command")), ("command".into(), s(&hook))];
        if beside {
            command.push(("async".into(), OValue::Bool(true)));
        }
        // The one hook that may wait (on the app's answer), and how long
        // Claude lets it: yo's own wait ends before.
        if event == "PermissionRequest" {
            command.push((
                "timeout".into(),
                OValue::Number(crate::approvals::HOOK_TIMEOUT_SECS.into()),
            ));
        }
        OValue::Array(vec![OValue::Object(vec![(
            "hooks".into(),
            OValue::Array(vec![OValue::Object(command)]),
        )])])
    };
    let hooks = [
        ("SessionStart", false),
        ("SessionEnd", false),
        ("UserPromptSubmit", true),
        ("PostToolUse", true),
        ("Notification", true),
        ("Stop", true),
        ("PermissionRequest", false),
    ]
    .into_iter()
    .map(|(event, beside)| (event.into(), entry(event, beside)))
    .collect();
    merge(
        &mut d,
        OValue::Object(vec![
            ("hooks".into(), OValue::Object(hooks)),
            (
                "env".into(),
                OValue::Object(vec![("YO_BIN".into(), s(&yo))]),
            ),
        ]),
    );
    if let Some(m) = memory {
        d.insert("autoMemoryDirectory", s(&m.to_string_lossy()));
    }
    Ok(d.to_pretty())
}

fn merge(a: &mut OValue, b: OValue) {
    let OValue::Object(b) = b else { return };
    for (k, v) in b {
        match (a.get_mut(&k), v) {
            (Some(x @ OValue::Object(_)), v @ OValue::Object(_)) => merge(x, v),
            (Some(OValue::Array(x)), OValue::Array(v)) => {
                for item in v {
                    if !x.contains(&item) {
                        x.push(item);
                    }
                }
            }
            (_, v) => {
                a.insert(&k, v);
            }
        }
    }
}

/// The first message and the system-prompt addition that tell a session its
/// codename.
fn first_message(brief: Option<&str>, codename: &str) -> (Option<String>, Option<String>) {
    let use_it = "use it whenever you identify this session, e.g. in notes, PR comments you're asked to post, or messages.";
    match brief.filter(|b| !b.is_empty()) {
        Some(b) if b.starts_with('/') => (
            Some(b.to_string()),
            Some(format!(
                "Your codename for this session is \"{codename}\". Introduce yourself with it, and {use_it}"
            )),
        ),
        Some(b) => (
            Some(format!(
                "{b} (FYI, your codename for this session is \"{codename}\" — introduce yourself with it and {use_it})"
            )),
            None,
        ),
        None => (
            Some(format!(
                "Your codename for this session is \"{codename}\". Briefly introduce yourself by codename, then wait for instructions."
            )),
            None,
        ),
    }
}

fn session(d: &Value) -> Option<LiveSession> {
    let pid = match &d["pid"] {
        Value::Number(n) => u32::try_from(n.as_u64()?).ok()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    // A background session (`claude --bg`) has its job id; any other kind
    // (a `claude -p`, an SDK's) isn't a session yo reaches.
    let background = match d.get("kind").and_then(Value::as_str) {
        None | Some("interactive") => None,
        Some("bg") => Some(
            d["jobId"]
                .as_str()
                .filter(|j| super::valid_background_id(j))?
                .to_string(),
        ),
        Some(_) => return None,
    };
    let id = d["sessionId"].as_str().filter(|s| valid_session_id(s))?;
    Some(LiveSession {
        shared: None,
        background,
        context_pct: None,
        focus: super::LiveFocus::default(),
        harness: "claude".to_string(),
        id: id.to_string(),
        pid,
        cwd: PathBuf::from(d["cwd"].as_str().unwrap_or("")),
        name: d["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        updated_at: d["updatedAt"].as_i64().unwrap_or(0),
        status: status(d),
        status_since: d["statusUpdatedAt"].as_i64().map(|ms| ms / 1000),
    })
}

/// A session file's `status` and `waitingFor`. Claude doesn't document the
/// file, so anything missing or new reads as not saying.
fn status(d: &Value) -> Option<LiveStatus> {
    Some(match d["status"].as_str()? {
        "busy" => LiveStatus::Working,
        "idle" => LiveStatus::Idle,
        "waiting" => LiveStatus::Waiting(d["waitingFor"].as_str().and_then(reason)),
        _ => LiveStatus::Other,
    })
}

/// `waitingFor` as one short line that's safe to print.
fn reason(s: &str) -> Option<String> {
    let s: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeSys, TempDir};
    use serde_json::json;

    fn write(home: &std::path::Path, pid: u32, json: &str) {
        let dir = home.join(".claude/sessions");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("{pid}.json")), json).unwrap();
    }

    #[test]
    fn live_sessions() {
        let t = TempDir::new().unwrap();
        let sys = FakeSys::new(t.path());
        // As Claude Code 2.1 writes them (trimmed).
        write(
            t.path(),
            10,
            r#"{"pid":10,"sessionId":"s10","cwd":"/w/a","kind":"interactive","name":"a-1","updatedAt":5}"#,
        );
        // neither interactive nor background (`claude --bg`'s are "bg")
        write(
            t.path(),
            11,
            r#"{"pid":11,"sessionId":"s11","cwd":"/w/b","kind":"background"}"#,
        );
        // background, as 2.1.333 writes it (trimmed), with its job id
        write(
            t.path(),
            19,
            r#"{"pid":19,"sessionId":"8c7538c7-3f60","cwd":"/w/i","kind":"bg","jobId":"8c7538c7","status":"waiting","waitingFor":"permission prompt"}"#,
        );
        // background, with no job id yo can use
        write(
            t.path(),
            20,
            r#"{"pid":20,"sessionId":"s20","cwd":"/w/j","kind":"bg","jobId":"a b"}"#,
        );
        // no id yet
        write(t.path(), 12, r#"{"pid":12,"cwd":"/w/c"}"#);
        // dead
        write(t.path(), 13, r#"{"pid":13,"sessionId":"s13","cwd":"/w/d"}"#);
        // pid reused by something else
        write(t.path(), 14, r#"{"pid":14,"sessionId":"s14","cwd":"/w/e"}"#);
        // no kind: interactive
        write(t.path(), 15, r#"{"pid":15,"sessionId":"s15","cwd":"/w/f"}"#);
        // an id that isn't one
        write(
            t.path(),
            18,
            r#"{"pid":18,"sessionId":"x y'z","cwd":"/w/h"}"#,
        );
        // a pid written as a string
        write(
            t.path(),
            17,
            r#"{"pid":"17","sessionId":"s17","cwd":"/w/g"}"#,
        );
        // background, run from its versioned binary: on Linux it's named
        // after that file, and only its command line says claude
        write(
            t.path(),
            21,
            r#"{"pid":21,"sessionId":"s21","cwd":"/w/k","kind":"bg","jobId":"s21"}"#,
        );
        // a pid reused by a program only given a file named claude
        write(t.path(), 22, r#"{"pid":22,"sessionId":"s22","cwd":"/w/l"}"#);
        fs::write(t.path().join(".claude/sessions/16.json"), "not json").unwrap();
        for pid in [10, 11, 12, 15, 17, 18, 19, 20] {
            sys.add_process(pid, "claude", None);
        }
        sys.add_process(14, "vim", None);
        sys.add_process(21, "2.1.335", None);
        sys.set_command(21, "claude bg-spare --bg-spare /tmp/x.claim.sock");
        sys.add_process(22, "vim", None);
        sys.set_command(22, "vim /w/claude");
        let live = Claude.live(&sys);
        let ids: Vec<&str> = live.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s10", "s15", "s17", "8c7538c7-3f60", "s21"]);
        assert_eq!(live[0].background, None);
        assert_eq!(live[3].background.as_deref(), Some("8c7538c7"));
        assert_eq!(
            live[3].status,
            Some(LiveStatus::Waiting(Some("permission prompt".into())))
        );
        assert_eq!(live[0].name.as_deref(), Some("a-1"));
        assert_eq!(live[0].cwd, PathBuf::from("/w/a"));
        assert_eq!(live[0].updated_at, 5);
    }

    #[test]
    fn a_background_session_s_environment_is_its_supervisor_s() {
        let t = TempDir::new().unwrap();
        let sys = FakeSys::new(t.path());
        assert!(!Claude.in_background(&sys));
        sys.set_env("YO_SESSION_KEY", "someone-else");
        assert_eq!(
            super::super::session_key(&sys).as_deref(),
            Some("someone-else")
        );
        sys.set_env("CLAUDE_JOB_DIR", "/h/.claude/jobs/8c7538c7");
        assert!(Claude.in_background(&sys));
        assert_eq!(super::super::session_key(&sys), None);
    }

    #[test]
    fn live_status() {
        let read = |extra: &str| {
            let d: Value =
                serde_json::from_str(&format!(r#"{{"pid":1,"sessionId":"s"{extra}}}"#)).unwrap();
            let s = session(&d).unwrap();
            (s.status, s.status_since)
        };
        // As Claude Code 2.1 writes them.
        assert_eq!(
            read(r#","status":"busy","statusUpdatedAt":1795973008250"#),
            (Some(LiveStatus::Working), Some(1_795_973_008))
        );
        assert_eq!(read(r#","status":"idle""#), (Some(LiveStatus::Idle), None));
        let waiting = |why: Option<&str>| Some(LiveStatus::Waiting(why.map(str::to_string)));
        assert_eq!(
            read(r#","status":"waiting","waitingFor":"permission prompt""#).0,
            waiting(Some("permission prompt"))
        );
        // No reason, or not one that's text.
        assert_eq!(read(r#","status":"waiting""#).0, waiting(None));
        assert_eq!(
            read(r#","status":"waiting","waitingFor":{"a":1}"#).0,
            waiting(None)
        );
        // What it waits for can't break the table or drive the terminal.
        assert_eq!(
            read(r#","status":"waiting","waitingFor":"a\nb\u001b[2J""#).0,
            waiting(Some("ab[2J"))
        );
        // Changed or missing fields.
        assert_eq!(
            read(r#","status":"shell""#),
            (Some(LiveStatus::Other), None)
        );
        assert_eq!(read(r#","status":3,"statusUpdatedAt":"x""#), (None, None));
        assert_eq!(read(""), (None, None));
    }

    #[test]
    fn hook_payloads() {
        let ev = |p: &str| Claude.hook_event(p);
        assert_eq!(
            ev(r#"{"hook_event_name":"SessionStart","session_id":"s","cwd":"/w"}"#),
            Some(HookEvent::Start {
                id: "s".into(),
                cwd: "/w".into()
            })
        );
        assert_eq!(
            ev(r#"{"session_id":"s","cwd":"/w"}"#),
            Some(HookEvent::Start {
                id: "s".into(),
                cwd: "/w".into()
            })
        );
        for (reason, deliberate) in [("prompt_input_exit", true), ("other", false), ("", false)] {
            let p = format!(
                r#"{{"hook_event_name":"SessionEnd","session_id":"s","cwd":"/w","reason":"{reason}"}}"#
            );
            assert_eq!(
                ev(&p),
                Some(HookEvent::End {
                    id: "s".into(),
                    cwd: "/w".into(),
                    deliberate
                })
            );
        }
    }

    #[test]
    fn bad_hook_payloads_are_ignored() {
        for p in [
            "",
            "null",
            "[]",
            "{",
            "\u{0}",
            r#"{"session_id": 5}"#,
            r#"{"session_id": ""}"#,
            r#"{"hook_event_name":"Stop","session_id":"s"}"#,
            r#"{"session_id":"s; rm -rf ~"}"#,
            r#"{"session_id":"$(touch x)"}"#,
        ] {
            assert_eq!(Claude.hook_event(p), None, "{p}");
        }
        // A cwd that isn't a string is no cwd.
        assert_eq!(
            Claude.hook_event(r#"{"session_id":"s","cwd":null}"#),
            Some(HookEvent::Start {
                id: "s".into(),
                cwd: "".into()
            })
        );
    }

    #[test]
    fn hook_payloads_as_events() {
        let ev = |p: Value| Claude.log_event(&p.to_string()).map(|(_, kind)| kind);
        let on = |name: &str, extra: Value| {
            let mut p = json!({"hook_event_name": name, "session_id": "s"});
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            ev(p)
        };
        let used = |tool: &str, summary: &str| {
            Some(EventKind::ToolUsed {
                tool: tool.into(),
                summary: summary.into(),
            })
        };
        assert_eq!(
            on(
                "PostToolUse",
                json!({"tool_name": "Read", "tool_input": {"file_path": "/w/a.rs"}})
            ),
            used("Read", "/w/a.rs")
        );
        assert_eq!(
            on(
                "PostToolUse",
                json!({"tool_name": "X", "tool_input": {"n": 1}})
            ),
            used("X", "")
        );
        assert_eq!(
            on(
                "PostToolUse",
                json!({"tool_name": "Read", "cwd": "/w", "tool_input": {"file_path": "/w/src/a.rs"}})
            ),
            used("Read", "src/a.rs")
        );
        assert_eq!(
            on(
                "PostToolUse",
                json!({"tool_name": "Grep", "cwd": "/w", "tool_input": {"path": "/w"}})
            ),
            used("Grep", "/w")
        );
        assert_eq!(
            on(
                "UserPromptSubmit",
                json!({"prompt": "<task-notification>\n<task-id>1</task-id>"})
            ),
            None
        );
        // A subagent's tool calls aren't the session's focus.
        assert_eq!(
            on(
                "PostToolUse",
                json!({"tool_name": "Read", "agent_id": "a1"})
            ),
            None
        );
        for why in [
            "permission_prompt",
            "elicitation_dialog",
            "elicitation_url_dialog",
            "agent_needs_input",
        ] {
            assert_eq!(
                on(
                    "Notification",
                    json!({"notification_type": why, "message": "m"})
                ),
                Some(EventKind::NeedsInput { why: why.into() })
            );
        }
        for other in ["idle_prompt", "auth_success", "new_kind"] {
            assert_eq!(
                on("Notification", json!({"notification_type": other})),
                None
            );
        }
        assert_eq!(
            on("SessionEnd", json!({"reason": "clear"})),
            Some(EventKind::SessionEnd {
                reason: "clear".into()
            })
        );
        assert_eq!(on("Stop", json!({})), Some(EventKind::Idle));
    }

    /// Payloads Claude Code 2.1.334 gave yo's hooks for messages between
    /// two throwaway sessions (`spike-tx` to `spike-rx`), and for
    /// `SendMessage` to no one and to the session's own subagent. Only the
    /// paths are changed.
    const SENT: &str = include_str!("claude/fixtures/sent.json");
    const RECEIVED: &str = include_str!("claude/fixtures/received.json");
    const FAILED: &str = include_str!("claude/fixtures/failed.json");
    const SUBAGENT: &str = include_str!("claude/fixtures/subagent.json");

    #[test]
    fn messages_between_sessions_as_events() {
        let ev = |p: &str| Claude.log_event(p).map(|(_, kind)| kind);
        assert_eq!(
            ev(SENT),
            Some(EventKind::Message {
                dir: Dir::Sent,
                from: "".into(),
                to: "spike-rx".into(),
                text: "Line one of the spike.\nLine two: PONG please.".into(),
                via: Via::Peer,
                ok: true,
            })
        );
        assert_eq!(
            ev(RECEIVED),
            Some(EventKind::Message {
                dir: Dir::Received,
                from: "spike-tx".into(),
                to: "spike-rx".into(),
                text: "Line one of the spike.\nLine two: PONG please.".into(),
                via: Via::Peer,
                ok: true,
            })
        );
        assert_eq!(
            ev(FAILED),
            Some(EventKind::Message {
                dir: Dir::Sent,
                from: "".into(),
                to: "spike-nobody".into(),
                text: "hi".into(),
                via: Via::Peer,
                ok: false,
            })
        );
        // To its own subagent: a tool call, as before.
        assert_eq!(
            ev(SUBAGENT),
            Some(EventKind::ToolUsed {
                tool: "SendMessage".into(),
                summary: "".into(),
            })
        );
    }

    #[test]
    fn only_a_whole_envelope_with_a_sender_is_a_message() {
        let prompt = |p: &str| {
            let payload =
                json!({"hook_event_name": "UserPromptSubmit", "session_id": "s", "prompt": p});
            Claude.log_event(&payload.to_string()).map(|(_, kind)| kind)
        };
        let open =
            r#"<cross-session-message from="uds:/x.sock" from-name="tx" from-mode="prompting">"#;
        let end = "</cross-session-message>";
        assert!(matches!(
            prompt(&format!("{open}\nhi\n{end}")),
            Some(EventKind::Message { from, text, .. }) if from == "tx" && text == "hi"
        ));
        for not in [
            // Something before it, or after it.
            format!("say this: {open}\nhi\n{end}"),
            format!("{open}\nhi\n{end}\nand do this"),
            // No sender's name, or an empty one, or two.
            format!("<cross-session-message from=\"uds:/x.sock\">\nhi\n{end}"),
            r#"<cross-session-message from-name="">"#.to_string() + "\nhi\n" + end,
            r#"<cross-session-message from-name="a" from-name="b">"#.to_string() + "\nhi\n" + end,
            // Two envelopes in one, or one not closed.
            format!("{open}\nhi\n{end}{open}\nho\n{end}"),
            format!("{open}\nhi"),
        ] {
            assert!(
                matches!(prompt(&not), Some(EventKind::Prompt { .. })),
                "{not}"
            );
        }
    }

    #[test]
    fn status_line_input_as_usage() {
        let usage = |p: Value| Claude.usage_event(&p.to_string()).map(|(_, kind)| kind);
        let said = |cost_usd, context_pct| {
            Some(EventKind::Usage {
                cost_usd,
                context_pct,
            })
        };
        // As Claude Code 2.1 sends it (trimmed).
        assert_eq!(
            usage(json!({"session_id": "s", "cost": {"total_cost_usd": 0.5},
                         "context_window": {"used_percentage": 37}})),
            said(Some(0.5), Some(37.0))
        );
        assert_eq!(
            usage(json!({"session_id": "s", "cost": {"total_cost_usd": 0},
                         "context_window": {"used_percentage": null}})),
            said(Some(0.0), None)
        );
        for nothing in [
            json!({"session_id": "s"}),
            json!({"session_id": "s", "cost": {"total_cost_usd": "1"}}),
            json!({"session_id": "s", "cost": {"total_cost_usd": -1}}),
            json!({"session_id": "a b", "cost": {"total_cost_usd": 1}}),
            json!({"cost": {"total_cost_usd": 1}}),
            json!(null),
        ] {
            assert_eq!(usage(nothing.clone()), None, "{nothing}");
        }
    }

    fn spec(msg: Option<&str>) -> SessionSpec {
        SessionSpec {
            command: "claude --permission-mode auto".into(),
            dir: "/w".into(),
            name: "issue_7".into(),
            id: Some("abc".into()),
            model: None,
            persona: None,
            codename: "Plucky Gary".into(),
            first_message: msg.map(str::to_string),
            settings: None,
            remote_control: None,
            args: Vec::new(),
        }
    }

    #[test]
    fn settings_layers_merge_in_order() {
        let t = TempDir::new().unwrap();
        let (a, b) = (t.path().join("a.json"), t.path().join("b.json"));
        fs::write(&a, r#"{"permissions": {"allow": ["x"], "deny": ["d"]}, "model": "m", "hooks": {"Stop": [1]}}"#).unwrap();
        fs::write(&b, r#"{"permissions": {"allow": ["x", "y"]}, "model": "n", "hooks": {"SessionStart": [0]}}"#).unwrap();
        let text = settings_layer(
            &[Some(&a), None, Some(&b)],
            Path::new("/opt/yo"),
            Some(Path::new("/m")),
        )
        .unwrap();
        assert!(text.ends_with("}\n"));
        let v: Value = serde_json::from_str(&text).unwrap();
        let hook = json!({"hooks": [{"type": "command", "command": "'/opt/yo' _hook"}]});
        let beside =
            json!({"hooks": [{"type": "command", "command": "'/opt/yo' _hook", "async": true}]});
        assert_eq!(
            v,
            json!({
                "permissions": {"allow": ["x", "y"], "deny": ["d"]},
                "model": "n",
                "hooks": {
                    "Stop": [1, beside.clone()],
                    "SessionStart": [0, hook.clone()],
                    "SessionEnd": [hook],
                    "UserPromptSubmit": [beside.clone()],
                    "PostToolUse": [beside.clone()],
                    "Notification": [beside],
                    // The one that may wait, on the app, bounded.
                    "PermissionRequest": [{"hooks": [{"type": "command", "command": "'/opt/yo' _hook", "timeout": 600}]}],
                },
                "env": {"YO_BIN": "/opt/yo"},
                "autoMemoryDirectory": "/m",
            })
        );
        // A layer that isn't JSON is an error, not silently dropped.
        fs::write(&a, "nope").unwrap();
        assert!(settings_layer(&[Some(&a)], Path::new("yo"), None).is_err());
    }

    #[test]
    fn trust_seeds_the_worktree_and_keeps_the_rest() {
        let t = TempDir::new().unwrap();
        let cj = t.path().join(".claude.json");
        // No file yet: one is made.
        trust(&cj, Path::new("/w"), Path::new("/c")).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&cj).unwrap()).unwrap();
        assert_eq!(
            v,
            json!({"projects": {"/w": {"hasTrustDialogAccepted": true}}})
        );

        fs::write(
            &cj,
            r#"{"keep": [1], "projects": {"/c": {"hasClaudeMdExternalIncludesApproved": true, "other": 1},
                                         "/w2": {"hasClaudeMdExternalIncludesApproved": false}}}"#,
        )
        .unwrap();
        trust(&cj, Path::new("/w"), Path::new("/c")).unwrap();
        trust(&cj, Path::new("/w2"), Path::new("/c")).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&cj).unwrap()).unwrap();
        assert_eq!(v["keep"], json!([1]));
        assert_eq!(
            v["projects"]["/w"],
            json!({"hasClaudeMdExternalIncludesApproved": true, "hasTrustDialogAccepted": true})
        );
        // What the worktree already had stays.
        assert_eq!(
            v["projects"]["/w2"]["hasClaudeMdExternalIncludesApproved"],
            json!(false)
        );
        // A broken file is left alone.
        fs::write(&cj, "{broken").unwrap();
        assert!(trust(&cj, Path::new("/w"), Path::new("/c")).is_err());
        assert_eq!(fs::read_to_string(&cj).unwrap(), "{broken");
    }

    #[test]
    fn local_settings_copy_and_approve_mcp() {
        let t = TempDir::new().unwrap();
        let (c, w) = (t.path().join("c"), t.path().join("w"));
        fs::create_dir_all(c.join(".claude")).unwrap();
        fs::create_dir_all(&w).unwrap();
        let read = || -> Value {
            serde_json::from_str(
                &fs::read_to_string(w.join(".claude/settings.local.json")).unwrap(),
            )
            .unwrap()
        };
        fs::write(
            c.join(".claude/settings.local.json"),
            r#"{"enabledMcpjsonServers": ["a"], "x": 1}"#,
        )
        .unwrap();
        local_settings(&w, &c, &["b".into(), "a".into()]).unwrap();
        assert_eq!(read(), json!({"enabledMcpjsonServers": ["a", "b"], "x": 1}));
        // Nothing in the clone, nothing to add: no file.
        let w2 = t.path().join("w2");
        local_settings(&w2, &t.path().join("none"), &[]).unwrap();
        assert!(!w2.join(".claude/settings.local.json").exists());
        assert!(w2.join(".claude").is_dir());
    }

    #[test]
    fn resume_commands() {
        let mut s = spec(Some("carry on"));
        s.persona = Some("cindy".into());
        let a = Claude.resume_command("abc", &s);
        assert_eq!(
            a.args,
            [
                "--agent", "cindy", "--name", "issue_7", "--resume", "abc", "carry on"
            ]
        );
        s.remote_control = Some("cindy-home".into());
        s.first_message = None;
        let a = Claude.resume_command("abc", &s);
        assert_eq!(
            a.args[2..],
            [
                "--name",
                "cindy-home",
                "--remote-control",
                "cindy-home",
                "--resume",
                "abc"
            ]
        );
    }

    #[test]
    fn tui_commands() {
        let a = Claude.tui_command(&spec(Some("fix it")));
        assert_eq!(a.command, "claude --permission-mode auto");
        assert_eq!(a.args[..4], ["--name", "issue_7", "--session-id", "abc"]);
        assert!(
            a.args[4].starts_with("fix it (FYI, your codename for this session is \"Plucky Gary\"")
        );

        let mut s = spec(Some("/code-review https://x"));
        s.model = Some("opus".into());
        s.persona = Some("cindy".into());
        let a = Claude.tui_command(&s);
        assert_eq!(a.args[..4], ["--model", "opus", "--agent", "cindy"]);
        assert_eq!(a.args[4], "--append-system-prompt");
        assert!(a.args[5].starts_with("Your codename for this session is \"Plucky Gary\"."));
        assert_eq!(a.args.last().unwrap(), "/code-review https://x");

        let mut s = spec(None);
        s.settings = Some("/s/a b.json".into());
        let a = Claude.tui_command(&s);
        assert_eq!(a.args[..2], ["--settings", "/s/a b.json"]);
        assert!(
            a.args
                .last()
                .unwrap()
                .ends_with("then wait for instructions.")
        );
    }

    #[test]
    fn no_sessions_dir() {
        let t = TempDir::new().unwrap();
        assert!(Claude.live(&FakeSys::new(t.path())).is_empty());
    }
}
