//! The command line, as clap parses it. Only syntax: what needs the config
//! (whether `--repo` names a repo, what `yo NAME` means) is checked when the
//! command runs.

use clap::{Args, Parser, Subcommand, ValueEnum};

/// What `yo --version` says. A release build has it from its tag (`cargo
/// xtask dist` sets `YO_VERSION`); any other build says the placeholder in
/// Cargo.toml.
pub const VERSION: &str = match option_env!("YO_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Start, find and tear down coding sessions, each on its own git worktree.
#[derive(Debug, Parser)]
#[command(
    name = "yo",
    version = VERSION,
    disable_help_subcommand = true,
    args_conflicts_with_subcommands = true,
    after_help = "`yo help` prints the full guide, with the repos yo can see."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    #[command(flatten)]
    pub up: Up,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// The full guide, and the repos, profiles and agents yo can see.
    Help,
    /// Show or change the config.
    Config {
        #[command(subcommand)]
        command: Option<ConfigCmd>,
    },
    /// The sessions in the ledger: what each is doing, those that need you
    /// first.
    #[command(visible_alias = "ls")]
    Sessions(Sessions),
    /// Messages between sessions, oldest first: who sent each to whom, how,
    /// and whether yo could confirm who sent it.
    Messages(Messages),
    /// The sessions, live, to move through and act on: focus, message,
    /// resume, tear down, sweep.
    Tui,
    /// Open the menu bar app (macOS), `yo.app` beside this yo: the
    /// sessions, how many need you, focus, acting on them, messages,
    /// notifications, and permission prompts to allow or deny.
    App,
    /// Reopen a session (no query: list them).
    Resume(Resume),
    /// Reopen every resumable session.
    ResumeAll(ResumeAll),
    /// Tear down the current session, or another (NAME), or the ones this
    /// one started (--children).
    #[command(visible_aliases = ["rm", "teardown"])]
    Down(Down),
    /// Remove worktrees whose work has landed.
    Sweep(Sweep),
    /// Record the current session in the ledger.
    Adopt(Adopt),
    /// Retitle the current session (no title: resync titles).
    Title { title: Option<String> },
    /// Drop a session from the ledger.
    Forget { query: String },
    /// List agents, or start or reach one's home.
    Agent(Agent),
    /// Install yo's skills, settings layer and statusline (run again after
    /// upgrading yo).
    Setup(Setup),
    /// Serve yo's tools (sessions, messages, start, send, down) to a
    /// harness over MCP, on stdin and stdout. `yo setup` registers it.
    Mcp,
    /// The harness's hook, run with its payload on stdin: keeps the ledger
    /// current and logs the event. The harness is named by Codex's hook;
    /// Claude's names none. `_session-hook` is its older name, which
    /// Codex's approved hook and sessions already running still call.
    #[command(name = "_hook", alias = "_session-hook", hide = true)]
    Hook { harness: Option<String> },
    /// Serves the yo API on stdin and stdout, a line of JSON per call and
    /// per reply, until stdin ends: what `yo app` runs (through yo-client).
    #[command(name = "_api", hide = true)]
    Api,
    /// Run by Claude's status line with its input on stdin: logs what the
    /// session has used.
    #[command(name = "_usage", hide = true)]
    Usage,
    /// Run by `down` from inside a session, detached: ends session ID
    /// (process PID) if it's still running once its tab has closed.
    #[command(name = "_end-session", hide = true)]
    EndSession {
        /// The runner whose tab closed (the default one when not given).
        #[arg(long)]
        runner: Option<String>,
        id: String,
        pid: u32,
    },
    /// Run by a resume from the pane it reuses, detached: types LINE into
    /// the runner's pane PANE once that yo (process PID) has exited and the
    /// shell on TTY is back.
    #[command(name = "_type-in-pane", hide = true)]
    TypeInPane {
        /// The runner showing PANE (the default one when not given).
        #[arg(long)]
        runner: Option<String>,
        pid: u32,
        tty: String,
        pane: String,
        title: String,
        marker: String,
        line: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// The config file and what it registers (the default).
    Show,
    /// The config file's path.
    Path,
    /// Edit the config in $EDITOR, then check it.
    Edit,
    /// Register a repo: a clone, a GitHub URL, or owner/repo.
    AddRepo {
        target: String,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        key: Option<String>,
    },
}

/// `yo sessions`: which to list, and how.
#[derive(Debug, Default, Args)]
pub struct Sessions {
    /// Only the sessions started to report back to SESSION (`--from`).
    #[arg(long, value_name = "SESSION", value_parser = nonempty)]
    pub from: Option<String>,
    /// Only the sessions waiting on you.
    #[arg(long)]
    pub needs_me: bool,
    /// Only repo R's sessions.
    #[arg(long, value_name = "R", value_parser = nonempty)]
    pub repo: Option<String>,
    /// Only harness H's sessions (claude, codex, agy).
    #[arg(long, value_name = "H", value_parser = nonempty)]
    pub harness: Option<String>,
    /// More columns (wide), or every field as JSON.
    #[arg(short, long, value_name = "FORMAT")]
    pub output: Option<Output>,
    /// Exactly these columns, comma-separated, in this order.
    #[arg(
        long,
        value_name = "COLUMNS",
        value_delimiter = ',',
        conflicts_with = "output"
    )]
    pub columns: Vec<Column>,
    /// Keep showing them, refreshed every 2 seconds, until ctrl-c.
    #[arg(long)]
    pub watch: bool,
}

/// `yo messages`: which to list, and how.
#[derive(Debug, Default, Args)]
pub struct Messages {
    /// Only the messages to or from SESSION.
    #[arg(value_name = "SESSION", value_parser = nonempty)]
    pub session: Option<String>,
    /// Only the messages to or from SESSION and the sessions it started.
    #[arg(long, value_name = "SESSION", value_parser = nonempty)]
    pub from: Option<String>,
    /// Every field, as JSON.
    #[arg(short, long, value_name = "FORMAT")]
    pub output: Option<JsonOutput>,
    /// Keep showing them, refreshed every 2 seconds, until ctrl-c.
    #[arg(long, conflicts_with = "output")]
    pub watch: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum JsonOutput {
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Output {
    Wide,
    Json,
}

/// A column of `yo sessions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Column {
    State,
    Name,
    Repo,
    Harness,
    Runner,
    Since,
    Title,
    Pid,
    SessionId,
    Codename,
    Agent,
    Branch,
    StartedBy,
    Created,
    Activity,
    Cost,
    Context,
    Tool,
    Prompt,
}

/// Where a session's tab goes.
#[derive(Debug, Default, Args)]
pub struct Window {
    /// A window of its own (in tmux, a tmux session of its own), not a tab
    /// in the shared one.
    #[arg(long, visible_alias = "window", overrides_with = "tab")]
    pub new_window: bool,
    /// A tab in the shared window.
    #[arg(long, overrides_with = "new_window")]
    pub tab: bool,
}

/// `yo [flags] [REPO|PROFILE] [INPUT] [EXTRA]`: start a session, or reach
/// the one NAME names.
#[derive(Debug, Default, Args)]
pub struct Up {
    /// The repo to work in.
    #[arg(long, value_name = "R")]
    pub repo: Option<String>,
    /// Run under profile P.
    #[arg(long, value_name = "P")]
    pub profile: Option<String>,
    /// No worktree: run in an existing directory.
    #[arg(long, visible_alias = "in-place", conflicts_with = "worktree")]
    pub here: bool,
    /// A worktree, over a `here` default.
    #[arg(long)]
    pub worktree: bool,
    #[command(flatten)]
    pub window: Window,
    /// Where an unknown repo from a URL goes: a profile, or guest.
    #[arg(long, value_name = "PROFILE|guest", value_parser = nonempty)]
    pub add_to: Option<String>,
    /// The tab's title.
    #[arg(long, value_name = "T", value_parser = nonempty)]
    pub title: Option<String>,
    /// The session to report back to.
    #[arg(long, value_name = "SESSION", value_parser = nonempty)]
    pub from: Option<String>,
    /// The model for this session.
    #[arg(long, value_name = "M", value_parser = model)]
    pub model: Option<String>,
    /// Run the session as agent NAME.
    #[arg(long, value_name = "NAME", value_parser = agent_name)]
    pub agent: Option<String>,
    /// The coding agent to run it on: claude, codex, agy.
    #[arg(long, value_name = "H", value_parser = agent_name)]
    pub harness: Option<String>,
    /// Where it runs: iterm, tmux, or bg (in the background).
    #[arg(long, value_name = "R", value_parser = runner_arg)]
    pub runner: Option<RunnerArg>,
    /// Run it in the background (Claude's `claude --bg`, a thread on yo's
    /// Codex app-server), with no tab: `yo NAME` takes it over in one.
    /// Short for --runner=bg.
    #[arg(long)]
    pub bg: bool,
    /// With a message for a running session: type it into its tab without
    /// bringing the tab forward.
    #[arg(long)]
    pub no_focus: bool,
    /// How a message reaches a running session: tab (typed in) or relay
    /// (a Claude session's SendMessage, as another session's message).
    /// Default: typed, else relayed when yo can't find its tab.
    #[arg(long, value_name = "tab|relay", value_parser = via)]
    pub via: Option<yo_core::reach::Via>,
    /// Say what would happen, and change nothing.
    #[arg(long, short = 'n')]
    pub dry_run: bool,
    /// `[REPO|PROFILE] [INPUT] [EXTRA]`: INPUT is a name, a branch, a PR or
    /// issue URL, or `-` for an unnamed session; EXTRA is a first message.
    #[arg(value_name = "ARGS", num_args = 0..=3)]
    pub args: Vec<String>,
    /// What came after `--`, folded into `args` by [`Cli::from_args`].
    #[arg(last = true, hide = true, num_args = 0..=3)]
    pub after_dashes: Vec<String>,
    /// Whether `--` was given: always create, even with a NAME that looks
    /// like a mistyped command.
    #[arg(skip)]
    pub dashes: bool,
}

impl Cli {
    /// Parse `args` (the program name first), with what came after `--`
    /// folded into the positional arguments.
    pub fn from_args<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        use clap::CommandFactory;
        let mut cli = Self::try_parse_from(args)?;
        let up = &mut cli.up;
        if !up.after_dashes.is_empty() {
            up.dashes = true;
            up.args.append(&mut up.after_dashes);
            if up.args.len() > 3 {
                return Err(Self::command().error(
                    clap::error::ErrorKind::TooManyValues,
                    "at most three arguments: [REPO|PROFILE] [INPUT] [EXTRA]",
                ));
            }
        }
        Ok(cli)
    }
}

/// Every visible command and alias, for the lookup's mistyped-command
/// check (`yo_core::resolve::near_command`), so new ones are covered.
/// Except `app`: one letter from `api`, `apt` and `ape`, names a session
/// or repo is likely to have, so `yo api` would be refused as a mistyping
/// of it. A mistyped `yo app` starts a session in its tab instead, which
/// is seen at once.
pub fn command_names() -> Vec<String> {
    use clap::CommandFactory;
    Cli::command()
        .get_subcommands()
        .filter(|c| !c.is_hide_set() && c.get_name() != "app")
        .flat_map(|c| {
            std::iter::once(c.get_name())
                .chain(c.get_visible_aliases())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[derive(Debug, Args)]
pub struct Resume {
    /// A name, session id (or 8+ character prefix), or directory.
    pub query: Option<String>,
    #[arg(long, value_name = "M", value_parser = model)]
    pub model: Option<String>,
    #[command(flatten)]
    pub window: Window,
}

#[derive(Debug, Args)]
pub struct ResumeAll {
    /// Say what would be resumed, and resume nothing.
    #[arg(long, short = 'n')]
    pub dry_run: bool,
    #[command(flatten)]
    pub window: Window,
}

#[derive(Debug, Args)]
pub struct Down {
    /// Another session to tear down, from outside it: its name, id or
    /// directory.
    #[arg(value_name = "NAME", conflicts_with = "children")]
    pub name: Option<String>,
    /// Tear down the sessions this one started (with --from naming it)
    /// that are done (Codex ones quit with /quit); those still working are
    /// skipped and listed.
    #[arg(long)]
    pub children: bool,
    /// Say what would happen, and change nothing.
    #[arg(long, short = 'n')]
    pub dry_run: bool,
    /// Don't ask (refuses to lose uncommitted work without --discard).
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// With --yes: throw away uncommitted work.
    #[arg(long, requires = "yes")]
    pub discard: bool,
}

#[derive(Debug, Args)]
pub struct Sweep {
    /// Remove what's listed (default: only list).
    #[arg(long)]
    pub apply: bool,
    /// Delete the swept worktrees' branches too.
    #[arg(long)]
    pub delete_branches: bool,
    #[arg(long)]
    pub include_stale: bool,
    #[arg(long)]
    pub include_suspended: bool,
    /// Only this repo (repeatable).
    #[arg(long = "repo", value_name = "R")]
    pub repos: Vec<String>,
}

#[derive(Debug, Args)]
pub struct Adopt {
    /// The session's id (default: this session's, from the harness).
    #[arg(long, value_name = "ID")]
    pub session_id: Option<String>,
    #[arg(long, value_name = "T")]
    pub title: Option<String>,
}

#[derive(Debug, Args)]
pub struct Agent {
    pub name: Option<String>,
    /// A message for its home.
    pub message: Option<String>,
    /// With a message for a running home: type it into its tab without
    /// bringing the tab forward.
    #[arg(long)]
    pub no_focus: bool,
    /// Say what would happen, and change nothing.
    #[arg(long, short = 'n')]
    pub dry_run: bool,
    #[arg(long, value_name = "M", value_parser = model)]
    pub model: Option<String>,
    #[command(flatten)]
    pub window: Window,
    /// `yo NAME --via=tab`'s, for NAME an agent (`--via=relay` refuses one).
    #[arg(skip)]
    pub via: Option<yo_core::reach::Via>,
}

#[derive(Debug, Args)]
pub struct Setup {
    /// Say what would happen, and change nothing.
    #[arg(long, short = 'n')]
    pub dry_run: bool,
    /// Take out what setup put in (your config stays).
    #[arg(long)]
    pub uninstall: bool,
    /// Link the files into this yo checkout instead of copying them, so
    /// edits there are live.
    #[arg(long, value_name = "CHECKOUT", conflicts_with = "uninstall")]
    pub link: Option<std::path::PathBuf>,
    /// Also merge yo's Claude settings into ~/.claude/settings.json (with
    /// --uninstall: take them back out).
    #[arg(long)]
    pub merge_settings: bool,
    /// Leave iTerm2's Claude Code workgroup alone.
    // The runners' setup: today only iTerm's, so the flag keeps its name.
    #[arg(long = "no-iterm")]
    pub no_runners: bool,
    /// Replace links that point somewhere unexpected.
    #[arg(long)]
    pub force: bool,
    /// Add yo's hooks to Codex's hooks file without asking (at a
    /// terminal, setup asks).
    #[arg(long, conflicts_with = "uninstall")]
    pub hooks: bool,
    /// Add yo's MCP server (yo mcp) to Claude and Codex without asking
    /// (at a terminal, setup asks).
    #[arg(long, conflicts_with = "uninstall")]
    pub mcp: bool,
}

fn nonempty(v: &str) -> Result<String, String> {
    if v.is_empty() {
        Err("needs a value".to_string())
    } else {
        Ok(v.to_string())
    }
}

/// A model alias or id. It ends up on a command line, so only the
/// characters model names use.
fn model(v: &str) -> Result<String, String> {
    let ok = !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:[]-".contains(c));
    if ok {
        Ok(v.to_string())
    } else {
        Err("expected an alias like opus, sonnet[1m] or haiku, or a full model id".to_string())
    }
}

/// `--runner`: a runner, or `bg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerArg {
    Tab(yo_core::runner::RunnerKind),
    /// In the background, through the harness's own background mode.
    Background,
}

impl Up {
    /// The runner `--runner` names, if it names one.
    pub fn runner_kind(&self) -> Option<yo_core::runner::RunnerKind> {
        match self.runner {
            Some(RunnerArg::Tab(k)) => Some(k),
            _ => None,
        }
    }

    /// `--bg`, or `--runner=bg`.
    pub fn background(&self) -> bool {
        self.bg || self.runner == Some(RunnerArg::Background)
    }
}

fn runner_arg(v: &str) -> Result<RunnerArg, String> {
    if v == "bg" {
        return Ok(RunnerArg::Background);
    }
    yo_core::runner::RunnerKind::parse(v)
        .map(RunnerArg::Tab)
        .ok_or_else(|| {
            let all: Vec<&str> = yo_core::runner::RunnerKind::ALL
                .iter()
                .map(|k| k.as_str())
                .chain(["bg"])
                .collect();
            format!("one of {}", all.join(", "))
        })
}

fn via(v: &str) -> Result<yo_core::reach::Via, String> {
    match v {
        "tab" => Ok(yo_core::reach::Via::Tab),
        "relay" => Ok(yo_core::reach::Via::Relay),
        _ => Err("one of tab, relay".to_string()),
    }
}

fn agent_name(v: &str) -> Result<String, String> {
    if yo_core::registry::valid_key(v) {
        Ok(v.to_string())
    } else {
        Err("names may only contain letters, digits, . _ -".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::from_args(std::iter::once("yo").chain(args.iter().copied()))
    }

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn subcommands_and_aliases() {
        assert!(matches!(
            parse(&["sessions"]).unwrap().command,
            Some(Command::Sessions(Sessions { from: None, .. }))
        ));
        assert!(matches!(
            parse(&["ls"]).unwrap().command,
            Some(Command::Sessions(Sessions { from: None, .. }))
        ));
        assert!(matches!(
            parse(&["rm"]).unwrap().command,
            Some(Command::Down(_))
        ));
        assert!(matches!(
            parse(&["config"]).unwrap().command,
            Some(Command::Config { command: None })
        ));
        assert!(matches!(
            parse(&["config", "path"]).unwrap().command,
            Some(Command::Config {
                command: Some(ConfigCmd::Path)
            })
        ));
        assert!(parse(&[]).unwrap().command.is_none());
    }

    #[test]
    fn anything_else_is_up_with_flags_anywhere() {
        let c = parse(&["--here", "api", "--title=T", "name", "--tab", "do it"]).unwrap();
        assert!(c.command.is_none());
        assert!(c.up.here);
        assert_eq!(c.up.title.as_deref(), Some("T"));
        assert!(c.up.window.tab && !c.up.window.new_window);
        let w = parse(&["--tab", "--new-window"]).unwrap();
        assert!(w.up.window.new_window && !w.up.window.tab);
        assert_eq!(c.up.args, ["api", "name", "do it"]);
        let c = parse(&["-", "prod is broken"]).unwrap();
        assert_eq!(c.up.args, ["-", "prod is broken"]);
        let c = parse(&["--repo", "api", "x"]).unwrap();
        assert_eq!(c.up.repo.as_deref(), Some("api"));
    }

    #[test]
    fn values_that_reach_command_lines_are_checked() {
        assert!(parse(&["--model=opus[1m]"]).is_ok());
        assert!(parse(&["--model=opus;rm"]).is_err());
        assert!(parse(&["--model="]).is_err());
        assert!(parse(&["--agent=a b"]).is_err());
        assert!(parse(&["--harness=a;b"]).is_err());
        assert_eq!(
            parse(&["--harness=codex", "x"])
                .unwrap()
                .up
                .harness
                .as_deref(),
            Some("codex")
        );
        assert!(parse(&["--title="]).is_err());
        assert!(parse(&["resume", "x", "--model=a b"]).is_err());
    }

    #[test]
    fn dashes_make_everything_after_positional() {
        let c = parse(&["--", "setup"]).unwrap();
        assert!(c.command.is_none());
        assert!(c.up.dashes);
        assert_eq!(c.up.args, ["setup"]);
        let c = parse(&["api", "--here", "--", "down", "--tab"]).unwrap();
        assert!(c.up.dashes && c.up.here && !c.up.window.tab);
        assert_eq!(c.up.args, ["api", "down", "--tab"]);
        assert!(!parse(&["setpu"]).unwrap().up.dashes);
        assert!(parse(&["a", "b", "--", "c", "d"]).is_err());
    }

    #[test]
    fn mistypes_of_the_real_commands() {
        let names = command_names();
        let near = |w| yo_core::resolve::near_command(w, names.iter().map(String::as_str));
        for (typo, cmd) in [
            ("setpu", "setup"),
            ("dwon", "down"),
            ("sesions", "sessions"),
            ("resme", "resume"),
            ("resume-al", "resume-all"),
            ("sl", "ls"),
            ("teardwon", "teardown"),
            ("agnet", "agent"),
            ("halp", "help"),
        ] {
            assert_eq!(near(typo), Some(cmd), "{typo}");
        }
        for name in [
            "feat",
            "api",
            "fix-login",
            "docs",
            "home",
            "test",
            "yo",
            "-",
        ] {
            assert_eq!(near(name), None, "{name}");
        }
        assert!(
            !names.iter().any(|n| n.starts_with('_')),
            "hidden ones left out"
        );
    }

    #[test]
    fn version() {
        let e = parse(&["--version"]).unwrap_err();
        assert_eq!(e.kind(), clap::error::ErrorKind::DisplayVersion);
        assert_eq!(e.to_string(), format!("yo {VERSION}\n"));
    }

    #[test]
    fn usage_errors() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--here", "--worktree"]).is_err());
        assert!(parse(&["a", "b", "c", "d"]).is_err());
        assert!(parse(&["forget"]).is_err());
        assert!(parse(&["down", "--discard"]).is_err());
        assert!(parse(&["setup", "--uninstall", "--link", "."]).is_err());
        assert!(parse(&["setup", "--uninstall", "--hooks"]).is_err());
        assert!(parse(&["sweep", "--nope"]).is_err());
        let s = parse(&["sweep", "--repo", "a", "--repo=b"]).unwrap();
        let Some(Command::Sweep(s)) = s.command else {
            panic!()
        };
        assert_eq!(s.repos, ["a", "b"]);
    }
}
