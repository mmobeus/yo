//! Harnesses: the coding agents' CLIs yo runs (`claude`, `codex`, `agy`). What's
//! specific to one lives in its module; the core asks through [`Harness`].

use std::path::{Path, PathBuf};

use crate::events::EventKind;
use crate::ledger::HookEvent;
use crate::paths::Paths;
use crate::plan::{Action, Note};
use crate::registry::{Registry, Repo};
use crate::sys::Sys;
use crate::{Ctx, Result};

pub mod agy;
pub mod claude;
pub mod codex;

/// The harness a ledger record without one ran on: every record before
/// harnesses were recorded.
pub const DEFAULT: &str = claude::NAME;

pub trait Harness: Send + Sync {
    /// `"claude"`, `"codex"`, `"agy"`: what a ledger record's `harness` says.
    fn name(&self) -> &str;
    /// Its command when nothing configures one, as shell words.
    fn default_command(&self) -> &str;
    /// The program its sessions run as, a process's name: its default
    /// command's first word, unless that runs another (`agy` runs
    /// `antigravity`).
    fn program(&self) -> &str {
        self.default_command()
            .split_whitespace()
            .next()
            .unwrap_or_default()
    }
    /// The environment variables that say where its own config is
    /// (`CLAUDE_CONFIG_DIR`), which a runner starting a clean environment
    /// for sessions keeps.
    fn config_vars(&self) -> &[&str] {
        &[]
    }
    /// Its command for a session of `repo` under profile `picked`, as
    /// configured (`harnesses.<name>`).
    fn command(&self, reg: &Registry, _repo: Option<&Repo>, _picked: Option<&str>) -> String {
        reg.command(self.name(), None, self.default_command())
    }
    /// Who picks a new session's id.
    fn ids(&self) -> IdPolicy;
    /// For a harness that reports its ids: the id of the session yo
    /// launched (`l`), if the harness has recorded it, other than those
    /// `taken`.
    fn reported_id(&self, _sys: &dyn Sys, _l: &Launch<'_>, _taken: &[String]) -> Option<String> {
        None
    }
    /// What a session asked to report back (`--from`) to session `to` is
    /// told: how it can reach `to` from here. By default it runs `yo TO
    /// 'REPORT'`, which types the report into `to`'s tab.
    fn report_back(&self, to: &str) -> String {
        format!(
            "When you finish, or get blocked on something only a person can decide, report back to the session named \"{to}\" by running `yo {} '<report>'`, which types the report into that session: a few lines on the outcome and where the work is (branch, PR, files). Do the work in this session; don't hand it back.",
            shell_word(to)
        )
    }
    /// How else to reach one of its running sessions when yo can't find
    /// its tab (`remote_control`: the session's Remote Control name), as
    /// it follows "reach it ". `None` (the default): there's no other way,
    /// short of ending it and resuming it.
    fn reach_hint(&self, _remote_control: Option<&str>) -> Option<String> {
        None
    }
    /// Its relay: how a message reaches one of its running sessions, by
    /// the session's name, as another session's (Claude: a `claude -p`
    /// with `SendMessage`). `None` (the default): its sessions take no
    /// message but what's typed into them.
    fn relay(&self) -> Option<&dyn Relay> {
        None
    }
    /// Its own background mode: sessions it runs with no tab, which its
    /// TUI can take over (Claude: `claude --bg`). `None` (the default):
    /// its sessions run only in a tab.
    fn background(&self) -> Option<&dyn Background> {
        None
    }
    /// Whether yo runs inside one of its background sessions, whose
    /// environment is its background server's, not the session's own: a
    /// `YO_SESSION_KEY` or tab there is whoever's started the server.
    fn in_background(&self, _sys: &dyn Sys) -> bool {
        false
    }
    /// How to quit one of its running sessions by typing into its terminal,
    /// the way a person would, for `down`: for a harness a signal doesn't
    /// end cleanly (Codex), and so quit this way whether it's idle or
    /// working. `None` (the default): yo doesn't type into it.
    fn quit_keys(&self) -> Option<QuitKeys> {
        None
    }
    /// Its sessions that are running now.
    fn live(&self, sys: &dyn Sys) -> Vec<LiveSession>;
    fn capabilities(&self) -> Capabilities;
    /// The command that starts its TUI for a new session.
    fn tui_command(&self, s: &SessionSpec) -> Argv;
    /// The command that reopens session `id` in its TUI, with
    /// `s.first_message` (if any) as its next prompt, as it is.
    fn resume_command(&self, id: &str, s: &SessionSpec) -> Argv;
    /// Where session `id` ran, from the harness's own records (running or
    /// not): what resuming it needs. `None` when it has no such record.
    fn session_cwd(&self, _sys: &dyn Sys, _id: &str) -> Option<PathBuf> {
        None
    }
    /// Its own setup for a session, before launch: for Claude, the settings
    /// layer, memory and trust. Nothing, for a harness with none.
    fn prepare(&self, _ctx: &Ctx, _p: &PrepareAsk<'_>) -> Result<Prepared> {
        Ok(Prepared::default())
    }
    /// The id of its session yo is running inside (yo run by one of its
    /// tools), if any.
    fn own_session(&self, _sys: &dyn Sys) -> Option<String> {
        None
    }
    /// Whether yo is running inside one of its sessions, id or not.
    fn inside(&self, sys: &dyn Sys) -> bool {
        self.own_session(sys).is_some()
    }
    /// Where its personas (yo's agents) are defined, relative to a
    /// checkout and to `HOME` alike (Claude: `.claude/agents`). `None`
    /// without `personas`.
    fn persona_dir(&self) -> Option<&'static str> {
        None
    }
    /// Its ledger hook's payload as a start or an end, for a harness with
    /// `ledger_hooks`. `None` for anything it doesn't recognize.
    fn hook_event(&self, _payload: &str) -> Option<HookEvent> {
        None
    }
    /// Its hook's payload as an event for the log, with the session's id,
    /// for a harness with `ledger_hooks`. `None` for anything it doesn't
    /// log.
    fn log_event(&self, _payload: &str) -> Option<(String, EventKind)> {
        None
    }
    /// Its hook's payload as a permission prompt the app may answer (a
    /// `PermissionRequest`), for a harness with `ledger_hooks`.
    fn permission_request(&self, _payload: &str) -> Option<Permission> {
        None
    }
    /// Whether its `PermissionRequest` hook may wait on the app for
    /// session `rec`: only where waiting hides no prompt a person could
    /// answer instead.
    fn waits_for_app(&self, _rec: &crate::ledger::Record) -> bool {
        false
    }
    /// Whether it shows its own permission prompt while its
    /// `PermissionRequest` hook runs, so a person may answer it there
    /// instead of in the app.
    fn prompt_beside_hook(&self) -> bool {
        false
    }
    /// Whether its hooks run for every one of its sessions, not only yo's
    /// (Codex's come from its own hooks file): the hook then acts only on
    /// sessions in the ledger.
    fn hooks_every_session(&self) -> bool {
        false
    }
    /// Its status line's input as a usage event, with the session's id, for
    /// a harness whose status line yo provides.
    fn usage_event(&self, _payload: &str) -> Option<(String, EventKind)> {
        None
    }
    /// What `yo setup` installs for it, from copies built into yo: files
    /// (skills, a settings layer), and the settings `--merge-settings`
    /// merges into its own. Nothing, for a harness with none.
    fn bundle(&self, _sys: &dyn Sys, _paths: &Paths) -> Bundle {
        Bundle::default()
    }
    /// The ledger hook `yo setup` can add to the harness's own hooks file,
    /// for a harness whose hooks can't come in per session (Codex). It
    /// runs for every session of the harness, yo's or not, so it's only
    /// added when asked. `None` for a harness with no such file.
    fn global_hook(&self, _sys: &dyn Sys) -> Option<GlobalHook> {
        None
    }
    /// `yo mcp` in the harness's own list of MCP servers, which `yo setup`
    /// adds when asked: a server for every session of the harness, as the
    /// person's own are. `None` for a harness with no such list.
    fn mcp_server(&self, _sys: &dyn Sys) -> Option<McpServer> {
        None
    }
}

/// A harness's way to message its running sessions as a peer, without
/// their tab: see "Messages" in the design.
pub trait Relay: Send + Sync {
    /// Sends `text` to its running session `to` (by its name, running the
    /// command it gives), and checks it arrived exactly. `Ok`: how it went, as it follows "delivered to TO "
    /// (Claude: "with SendMessage, from yo-relay"). `Error::Failed`: it
    /// wasn't delivered, and why.
    fn send(&self, ctx: &Ctx, to: &crate::plan::RelayTo, text: &str) -> Result<String>;
    /// The name the session hears a relayed message from (Claude:
    /// `yo-relay`), which [`crate::messages`] pairs with yo's own log of
    /// the send.
    fn sender(&self) -> &str;
}

/// A harness's own background mode ([`Harness::background`]): see
/// "Background sessions" in the design. Each takes the harness's command
/// as configured (`command`, shell words); one that addresses a session
/// takes its background id (`bg`: Claude's job id, Codex's thread id).
pub trait Background: Send + Sync {
    /// What starts `s` in the background, returning at once with its
    /// background id.
    fn start(&self, s: &SessionSpec) -> BgCall;
    /// For a start that's a [`BgCall::Command`]: the background id in what
    /// it printed.
    fn started(&self, _out: &str) -> Option<String> {
        None
    }
    /// What starts stopped session `id` (its session id) again in the
    /// background, as it was. `None`: nothing needs to, since it starts
    /// again when it's taken over or sent a message (Codex's).
    fn wake(&self, command: &str, id: &str) -> Option<BgCall>;
    /// The command a tab runs to take over session `bg`: its TUI, on the
    /// live session.
    fn take_over(&self, sys: &dyn Sys, command: &str, bg: &str) -> Argv;
    /// What stops session `bg`, keeping its conversation.
    fn stop(&self, command: &str, bg: &str) -> BgCall;
    /// Whether a process running command line `line` is taking over `bg`.
    fn taking_over(&self, line: &str, bg: &str) -> bool;
    /// Makes a [`BgCall::Server`] call: for a start, the background id.
    fn call(
        &self,
        _ctx: &Ctx,
        _call: &ServerCall,
        _notes: &mut Vec<String>,
    ) -> Result<Option<String>> {
        Err(crate::Error::Refused(
            "this harness's background mode has no server".to_string(),
        ))
    }
    /// Whether its harness ends a session of its own accord when it's idle
    /// with no one attached (Codex's server unloads the thread, and its
    /// `SessionEnd` hook fires): an end its hook reports is then no one's
    /// choice, and the session stays resumable.
    fn unloads_idle(&self) -> bool {
        false
    }
    /// Gets what a takeover joins ready, before a tab opens running
    /// [`Background::take_over`]'s command (`program`): Codex's server,
    /// started if it isn't running. Nothing, by default.
    fn ready(&self, _ctx: &Ctx, _program: &str, _notes: &mut Vec<String>) -> Result<()> {
        Ok(())
    }
    /// Whether it takes a message in the person's voice with no tab
    /// ([`Background::send`]). Without (Claude's), a message is typed into
    /// the tab taking it over.
    fn sends(&self) -> bool {
        false
    }
    /// Sends `text` to session `bg` as the person's next prompt, with no
    /// tab, starting it again if it had stopped: how it went, as it follows
    /// "sent to NAME " (Codex: "as a new turn").
    fn send(
        &self,
        _ctx: &Ctx,
        _command: &str,
        _bg: &str,
        _text: &str,
        _notes: &mut Vec<String>,
    ) -> Result<String> {
        Err(crate::Error::Refused(
            "this harness's background sessions take messages only in their TUI".to_string(),
        ))
    }
}

/// What a background mode does to start, wake or stop a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BgCall {
    /// A command yo runs with `sh`, in the session's directory (Claude's).
    /// A start's prints the background id ([`Background::started`]).
    Command(Argv),
    /// A call to the harness's server ([`Background::call`]).
    Server(ServerCall),
}

impl BgCall {
    /// What a plan says it does.
    pub fn line(&self) -> String {
        match self {
            BgCall::Command(a) => a.line(),
            BgCall::Server(c) => c.line(),
        }
    }

    /// How it does it, in a few words, for a confirmation (`claude stop`,
    /// `its turn interrupted`).
    pub fn how(&self) -> String {
        match self {
            BgCall::Command(a) => {
                let program = a.command.split_whitespace().last().unwrap_or_default();
                match a.args.first() {
                    Some(verb) => format!("{program} {verb}"),
                    None => program.to_string(),
                }
            }
            BgCall::Server(ServerCall::Start { .. }) => "a new thread on its server".to_string(),
            BgCall::Server(ServerCall::Stop { ending: true, .. }) => {
                "once its turn ends".to_string()
            }
            BgCall::Server(ServerCall::Stop { .. }) => "its turn interrupted".to_string(),
        }
    }
}

/// A call to the server a harness runs its background sessions on (Codex's
/// app-server, yo's own). `program`: the harness's command, flags left out,
/// which the server runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerCall {
    /// A new session in `dir`, told `instructions` (its codename), on
    /// `model`, with `brief` as its first prompt.
    Start {
        program: String,
        dir: PathBuf,
        instructions: String,
        model: Option<String>,
        brief: String,
    },
    /// Session `id`'s running turn interrupted. `ending`: yo runs inside
    /// it, as one of its turn's commands, which the interrupt would cut
    /// short; its turn is left to end on its own.
    Stop {
        program: String,
        id: String,
        ending: bool,
    },
}

impl ServerCall {
    pub fn line(&self) -> String {
        match self {
            ServerCall::Start {
                program,
                dir,
                model,
                ..
            } => format!(
                "{program} app-server (yo's): a new thread in {}{}, with its brief as the first turn",
                dir.display(),
                model
                    .as_ref()
                    .map(|m| format!(" on {m}"))
                    .unwrap_or_default()
            ),
            ServerCall::Stop {
                program,
                id,
                ending,
            } => {
                if *ending {
                    format!("{program} app-server (yo's): thread {id} left to end its turn")
                } else {
                    format!("{program} app-server (yo's): thread {id}'s turn interrupted")
                }
            }
        }
    }
}

/// A harness's hooks file, and yo's hooks in it (one command, for each
/// event yo hooks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalHook {
    pub path: PathBuf,
    /// The hooks' command for this yo.
    pub command: String,
    /// The command of a hook of yo's in the file now, if it has one.
    pub installed: Option<String>,
    /// Whether every hook yo adds is there, running `command`.
    pub current: bool,
    /// Whether the harness has approved each hook of yo's that's there,
    /// and there is one. Always true for a harness that doesn't ask.
    pub approved: bool,
    /// The file with yo's hooks running `command`, or without them. `None`
    /// when the file isn't shaped like a hooks file (or, for `without`,
    /// has no hook of yo's).
    pub with: Option<String>,
    pub without: Option<String>,
    /// What the hook is for (a sentence or two), and how it's approved, for
    /// the person.
    pub offer: &'static str,
    pub approve: &'static str,
}

/// `yo mcp` in a harness's config file ([`Harness::mcp_server`]), as it
/// is now and as `yo setup` would write it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServer {
    pub path: PathBuf,
    /// A server named `yo` is in the file.
    pub installed: bool,
    /// It's yo's, running this yo's `mcp`.
    pub current: bool,
    /// The file with yo's server running this yo, or without it. `None`
    /// when the file isn't one yo can edit that way (or, for `without`,
    /// has no server of yo's).
    pub with: Option<String>,
    pub without: Option<String>,
}

/// What `yo setup` says before asking to add `yo mcp` to a harness.
pub const MCP_OFFER: &str = "yo can add its MCP server, yo mcp, to {harness}: tools (sessions, \
messages, start, send, down) a session calls rather than running yo in a shell, each under \
{harness}'s own permissions. It's there for every {harness} session.";

/// The arguments a harness runs yo with for its MCP server.
pub const MCP_ARGS: &[&str] = &["mcp"];

/// What's typed to quit a session ([`Harness::quit_keys`]): `clear`, which
/// empties its input box so a draft there isn't sent, then `line`, then
/// Enter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuitKeys {
    pub clear: String,
    pub line: String,
}

/// A session yo launched, as a harness that reports its ids is asked for
/// the one it started.
#[derive(Clone, Copy, Debug)]
pub struct Launch<'a> {
    pub dir: &'a Path,
    /// When yo launched it, in unix seconds.
    pub since: i64,
    /// The codename yo told it, which only this launch has been given.
    pub codename: &'a str,
}

/// Who picks a new session's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdPolicy {
    /// yo does, and passes it at launch (Claude: `--session-id`), so the
    /// ledger has it from the start.
    Picked,
    /// The harness does, and yo learns it after launch.
    Reported,
}

/// A harness's part of `yo setup`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bundle {
    pub items: Vec<Bundled>,
    pub global: Option<GlobalSettings>,
}

/// A file or directory yo installs, built into the binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundled {
    /// Where it lives in a yo checkout (`claude/skills/yo-down`): what
    /// `--link` links to, and how a link an older install made is known.
    pub rel: &'static str,
    pub dest: PathBuf,
    pub kind: BundledKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BundledKind {
    File {
        text: &'static str,
        exec: bool,
    },
    /// A directory of files: `(name, text)`.
    Dir(Vec<(&'static str, &'static str)>),
}

/// Settings merged into the harness's own settings file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalSettings {
    pub path: PathBuf,
    /// JSON, as an object.
    pub layer: &'static str,
}

/// What a harness has beyond the required parts. Anything it lacks shows
/// up as "not available", never as a failure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// A settings layer composed per session (Claude: `--settings`).
    pub settings_layer: bool,
    /// Shared memory (Claude: `autoMemoryDirectory`).
    pub memory: bool,
    /// Personas: yo's `agents` (Claude: `--agent`).
    pub personas: bool,
    /// Hooks that call yo back: those that keep the ledger current
    /// (Claude: `SessionStart`, `SessionEnd` calling `yo _hook`), and any
    /// that feed the event log.
    pub ledger_hooks: bool,
    pub remote_control: bool,
    /// `--model`
    pub models: bool,
    /// Its own report of a running session says when it waits on a person
    /// (Claude: its session file). Without it, a `needs_input` its hook
    /// logged after the session last did anything says so.
    pub says_waiting: bool,
    /// Its hook logs each prompt a session is given (Claude's
    /// `UserPromptSubmit`), which a session's history lists. Codex's hooks
    /// log none: its prompts are only in its rollout.
    pub logs_prompts: bool,
}

/// What a harness needs to start a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSpec {
    /// The harness's command, as configured: shell words, not one program
    /// (`claude --permission-mode auto`).
    pub command: String,
    pub dir: PathBuf,
    /// yo's name for the session, passed on so others can address it.
    pub name: String,
    /// The session id, when the harness lets yo pick it.
    pub id: Option<String>,
    pub model: Option<String>,
    pub persona: Option<String>,
    /// "Plucky Gary": yo picks it; the harness decides how the session is told.
    pub codename: String,
    /// What the session is asked to do, without the codename.
    pub first_message: Option<String>,
    /// A settings layer [`Harness::prepare`] composed for it.
    pub settings: Option<PathBuf>,
    /// A Remote Control name (an agent's home), which the session takes as
    /// its name too.
    pub remote_control: Option<String>,
    /// Flags [`Harness::prepare`] chose for it, after its own.
    pub args: Vec<String>,
}

/// What a harness's setup is for.
pub struct PrepareAsk<'a> {
    pub repo: Option<&'a Repo>,
    /// The profile picked (`--profile`, `yo <profile>`).
    pub picked: Option<&'a str>,
    /// What the session is filed under: its repo, profile or directory.
    pub label: &'a str,
    pub dir: &'a Path,
    pub mode: crate::registry::Mode,
    /// The main clone of a worktree yo just made from a trusted repo: its
    /// per-folder state is copied over. `None` in place, or for a repo
    /// yo doesn't pre-trust.
    pub trusted_clone: Option<&'a Path>,
    /// The directory is a worktree yo made from a repo it trusts, whether
    /// just made (`trusted_clone`) or resumed: one a harness that trusts
    /// per session (agy) may trust. Never a guest repo's.
    pub trusted: bool,
    /// The harness's command, as configured (with `harnesses.<name>.args`).
    pub command: &'a str,
    /// It starts in the background ([`Harness::background`]), with no tab
    /// to ask the person anything in.
    pub background: bool,
}

/// A harness's setup: steps to run, what to say, and a settings layer and
/// flags for the launch.
#[derive(Debug, Default)]
pub struct Prepared {
    pub notes: Vec<Note>,
    pub actions: Vec<Action>,
    pub settings: Option<PathBuf>,
    pub args: Vec<String>,
}

/// A step only one harness knows how to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prep {
    Claude(claude::Prep),
    Codex(codex::Prep),
}

impl Prep {
    pub fn run(&self, sys: &dyn Sys) -> Result<()> {
        match self {
            Prep::Claude(p) => p.run(sys),
            Prep::Codex(p) => p.run(sys),
        }
    }

    /// The step, for a dry run.
    pub fn planned(&self) -> &'static str {
        match self {
            Prep::Claude(p) => p.planned(),
            Prep::Codex(p) => p.planned(),
        }
    }

    /// The step, as it runs.
    pub fn doing(&self) -> &'static str {
        match self {
            Prep::Claude(p) => p.doing(),
            Prep::Codex(p) => p.doing(),
        }
    }

    /// What its failure means, for a warning: a failed step doesn't stop
    /// the session, the harness just asks.
    pub fn failed(&self) -> &'static str {
        match self {
            Prep::Claude(p) => p.failed(),
            Prep::Codex(p) => p.failed(),
        }
    }
}

/// A command to run in a terminal: variables, the configured command (shell
/// words, used as they are), then arguments (each quoted when it's written
/// out when it needs it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Argv {
    pub env: Vec<(String, String)>,
    pub command: String,
    pub args: Vec<String>,
}

impl Argv {
    /// The single shell line a terminal runs: `K='v' command 'arg' ...`.
    pub fn line(&self) -> String {
        let mut words: Vec<String> = self
            .env
            .iter()
            .map(|(k, v)| format!("{k}={}", single_quote(v)))
            .collect();
        words.push(self.command.clone());
        words.extend(self.args.iter().map(|a| shell_word(a)));
        words.join(" ")
    }
}

/// `s` as one shell word: as it is when it's only characters no shell
/// treats specially, else [`single_quote`]d.
pub fn shell_word(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        s.to_string()
    } else {
        single_quote(s)
    }
}

/// `s` in single quotes, with each `'` as `'\''`: safe on a shell line and
/// still readable there (unlike `printf %q`'s backslashes).
pub fn single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// What a running session is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveStatus {
    Working,
    /// Done with its turn, waiting for a prompt.
    Idle,
    /// Blocked until someone answers it, and on what, if it says.
    Waiting(Option<String>),
    /// Something yo doesn't know.
    Other,
}

/// A session a harness says is running.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveSession {
    /// The harness's name for itself.
    pub harness: String,
    /// The harness's session id.
    pub id: String,
    pub pid: u32,
    pub cwd: PathBuf,
    /// The harness's name for the session, if it has one.
    pub name: Option<String>,
    /// When the harness last updated it, in its own units (Claude: unix ms).
    /// Only compared with others from the same harness.
    pub updated_at: i64,
    /// What it's doing, by the harness's own report (Claude: its session
    /// file's `status`). `None`: the harness doesn't say.
    pub status: Option<LiveStatus>,
    /// When `status` last changed, in unix seconds.
    pub status_since: Option<i64>,
    /// Set when `pid` is a background server that runs other sessions too
    /// (Codex's shared daemon), with how a person deals with this one there.
    /// yo never signals or types into such a process, and what's in its
    /// environment (a tab, a record) isn't this session's.
    pub shared: Option<String>,
    /// Its background id, for a session the harness runs in the background
    /// ([`Harness::background`]): it has no tab of its own, `pid` is the
    /// harness's, and its environment is its background server's.
    pub background: Option<String>,
    /// How full its context is, in percent, where the harness's own report
    /// says (Codex: its rollout). A harness that logs usage says it there.
    pub context_pct: Option<f32>,
    /// What it was last doing, where the harness's own report says (Codex:
    /// its rollout). A harness with hooks says it in the event log.
    pub focus: LiveFocus,
}

/// A session's last prompt and tool, by the harness's own report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveFocus {
    pub prompt: Option<String>,
    pub tool: Option<String>,
    pub tool_summary: Option<String>,
    /// When it last wrote anything, in unix seconds.
    pub activity: Option<i64>,
}

/// Whether running process `pid` is `program` (`claude`, `codex`): by its
/// command name, or else by the program its command line starts with.
/// Linux names a process after the file it runs, so Claude run from its
/// versioned binary (as its background sessions are) shows as `2.1.335`,
/// while its command line still starts `claude`. macOS gives the whole
/// path, which names it either way.
pub fn runs(sys: &dyn Sys, pid: u32, program: &str) -> bool {
    let procs = sys.procs();
    procs.comm(pid).is_some_and(|c| c.contains(program))
        || procs.command(pid).is_some_and(|c| {
            c.split_whitespace()
                .next()
                .and_then(|w| w.rsplit('/').next())
                == Some(program)
        })
}

/// Whether two paths name the same directory, as written or resolved
/// (`/tmp` is `/private/tmp`).
pub(crate) fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

/// A permission prompt from a harness's `PermissionRequest` hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    /// The session's id.
    pub session: String,
    pub tool: String,
    /// The tool's whole input, as JSON text.
    pub input: String,
    pub cwd: String,
}

/// A `PermissionRequest` hook's payload, which Claude and Codex give alike:
/// `session_id`, `tool_name`, `tool_input` and `cwd`.
pub(crate) fn permission_payload(payload: &str) -> Option<Permission> {
    let d: serde_json::Value = serde_json::from_str(payload).ok()?;
    let s = |k: &str| d.get(k).and_then(serde_json::Value::as_str);
    if s("hook_event_name")? != "PermissionRequest" {
        return None;
    }
    let input = d.get("tool_input").unwrap_or(&serde_json::Value::Null);
    Some(Permission {
        session: s("session_id").filter(|i| valid_session_id(i))?.to_string(),
        tool: s("tool_name")?.to_string(),
        input: serde_json::to_string_pretty(input).ok()?,
        cwd: s("cwd").unwrap_or("").to_string(),
    })
}

/// Whether `id` looks like a session id yo can pass on: letters, digits,
/// `-` and `_`, at most 128 of them. It ends up on command lines
/// (`--resume <id>`), so anything else is no id at all.
pub fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// `YO_SESSION_KEY`, the ledger record yo launched this session for, when
/// it's this session's own: inside a background session the environment is
/// its server's ([`Harness::in_background`]), and a key there is whoever's
/// started the server.
pub fn session_key(sys: &dyn Sys) -> Option<String> {
    sys.env_nonempty("YO_SESSION_KEY")
        .filter(|_| !all().iter().any(|h| h.in_background(sys)))
}

/// Whether `b` looks like a background id yo can pass on (Claude's job id,
/// `8c7538c7`): letters, digits, `-` and `_`, at most 64 of them. It ends
/// up on command lines.
pub fn valid_background_id(b: &str) -> bool {
    !b.is_empty() && b.len() <= 64 && valid_session_id(b)
}

/// Whether the person can be asked a question: at a terminal, and outside
/// a harness's session (whose terminal isn't the person's).
pub fn can_ask(sys: &dyn Sys) -> bool {
    sys.interactive() && !all().iter().any(|h| h.inside(sys))
}

/// Every harness yo has.
pub fn all() -> Vec<Box<dyn Harness>> {
    vec![
        Box::new(claude::Claude),
        Box::new(codex::Codex),
        Box::new(agy::Agy),
    ]
}

/// A configured command's program, with any variables it sets before it
/// (`CODEX_HOME=... codex`), and none of its flags.
pub fn program_words(command: &str) -> String {
    let mut words: Vec<&str> = Vec::new();
    for w in command.split_whitespace() {
        let assigns = w.split_once('=').is_some_and(|(k, _)| {
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        words.push(w);
        if !assigns {
            break;
        }
    }
    words.join(" ")
}

/// What refuses a background session for a harness with no background
/// mode: which harnesses have one.
pub fn no_background(harness: &str) -> crate::Error {
    let with: Vec<String> = all()
        .iter()
        .filter(|h| h.background().is_some())
        .map(|h| h.name().to_string())
        .collect();
    crate::Error::Refused(format!(
        "{harness} has no background mode (--bg runs: {})",
        with.join(", ")
    ))
}

/// The program each harness runs ([`Harness::program`]): the job names
/// iTerm2's triggers watch for, to put its tab in yo's workgroup.
pub fn programs() -> Vec<String> {
    all()
        .iter()
        .map(|h| h.program().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// Every harness's [`Harness::config_vars`].
pub fn config_vars() -> Vec<String> {
    all()
        .iter()
        .flat_map(|h| h.config_vars().iter().map(|v| (*v).to_string()))
        .collect()
}

/// The harness named `name`, among `all`.
pub fn find<'a>(all: &'a [Box<dyn Harness>], name: &str) -> Result<&'a dyn Harness> {
    all.iter()
        .find(|h| h.name() == name)
        .map(|h| &**h)
        .ok_or_else(|| {
            let names: Vec<&str> = all.iter().map(|h| h.name()).collect();
            crate::Error::Refused(format!(
                "no harness '{name}' (yo has: {})",
                names.join(", ")
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{CommandSpec, RealSys, Sys};

    #[test]
    fn programs_are_what_each_harness_runs() {
        assert_eq!(programs(), ["claude", "codex", "antigravity"]);
    }

    #[test]
    fn quoting_survives_the_shell() {
        // Through a real `sh`: what goes in comes back out.
        for s in [
            "",
            "plain",
            "it's",
            "'",
            "''",
            "a b\tc",
            "$HOME `id` $(id) \\ \" ! * ? ~ #",
            "line\nbreak",
            "é ✓",
            "--flag=v",
            "~",
            "a,b",
        ] {
            for word in [single_quote(s), shell_word(s)] {
                let spec = CommandSpec::new("sh")
                    .arg("-c")
                    .arg(format!("printf %s {word}"));
                let out = RealSys.cmd().run(&spec).unwrap();
                assert_eq!(String::from_utf8(out.stdout).unwrap(), s, "{s:?}");
            }
        }
    }

    #[test]
    fn lines() {
        let a = Argv {
            env: vec![("K".into(), "a b".into())],
            command: "claude --permission-mode auto".into(),
            args: vec!["--session-id".into(), "x".into(), "it's".into()],
        };
        assert_eq!(
            a.line(),
            "K='a b' claude --permission-mode auto --session-id x 'it'\\''s'"
        );
    }

    /// A background mode with only what every one must have: no server,
    /// and no way to send.
    struct Bare;

    impl Background for Bare {
        fn start(&self, _s: &SessionSpec) -> BgCall {
            BgCall::Command(Argv::default())
        }
        fn wake(&self, _command: &str, _id: &str) -> Option<BgCall> {
            None
        }
        fn take_over(&self, _sys: &dyn Sys, _command: &str, _bg: &str) -> Argv {
            Argv::default()
        }
        fn stop(&self, _command: &str, _bg: &str) -> BgCall {
            BgCall::Command(Argv::default())
        }
        fn taking_over(&self, _line: &str, _bg: &str) -> bool {
            false
        }
    }

    #[test]
    fn a_background_mode_without_a_server_or_sends_refuses_them() {
        let t = crate::fake::TempDir::new().unwrap();
        let sys = std::sync::Arc::new(crate::fake::FakeSys::new(t.path()));
        let ctx = Ctx::load(sys, t.path()).unwrap();
        let stop = ServerCall::Stop {
            program: "x".into(),
            id: "i".into(),
            ending: false,
        };
        assert!(matches!(
            Bare.call(&ctx, &stop, &mut Vec::new()),
            Err(crate::Error::Refused(_))
        ));
        assert!(!Bare.sends());
        assert!(!Bare.unloads_idle());
        assert!(matches!(
            Bare.send(&ctx, "x", "i", "hi", &mut Vec::new()),
            Err(crate::Error::Refused(_))
        ));
        assert!(Bare.ready(&ctx, "x", &mut Vec::new()).is_ok());
        // And a harness with no background mode at all is refused, naming
        // those that have one.
        assert_eq!(
            no_background("x").to_string(),
            "x has no background mode (--bg runs: claude, codex)"
        );
    }
}
