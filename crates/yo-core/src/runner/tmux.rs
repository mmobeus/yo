//! The tmux runner: a session in a tmux window, with a shell split beside
//! it. See "tmux, method by method" in `docs/design/core.md`.
//!
//! A tab is a tmux window (`@3`) and a session's pane a pane (`%12`): both
//! ids are unique on their server, and start again when it restarts, so a
//! recorded window is confirmed by its terminal or its title before it's
//! closed, as an iTerm tab is. yo's shared window is a tmux session named
//! after the group (`yo`); `--new-window` gets a tmux session of its own.
//!
//! tmux lists every pane, whatever its window shows, so a session whose
//! terminal is listed nowhere is gone, never hidden. Killing a window hangs
//! up what runs in it, so no session outlives its window.
//!
//! The title is the window's name. A window named when it's made, or by
//! `rename-window`, has `automatic-rename` off, and `allow-rename` is off by
//! default, so the titles the harnesses set don't replace it. yo also keeps
//! it as the window option `@yo-title`, and marks a session's pane with the
//! pane option `@yo-session` (its ledger key) for a resume to reuse.
//!
//! **Which server:** inside tmux, the one yo runs in (`$TMUX`), so its own
//! pane is on the server yo talks to; else the `tmuxSocket` setting (a
//! name, for `-L`, or a path, for `-S`), else tmux's default.
//!
//! **A server yo starts** gets a clean environment: every pane on it
//! inherits the server's, so one started from inside a harness's session
//! would hand that session's identity (`CLAUDE_CODE_*`, `CODEX_THREAD_ID`,
//! `YO_SESSION_KEY`) to every session after it. It's started as a terminal
//! app starts a tab: with only the login's own variables ([`KEEP`]), and the
//! login shell builds the rest.
//!
//! Every value reaches tmux as an argument of its own. Two traps: tmux
//! reads its arguments as a list of commands, so an argument ending in `;`
//! ends a command and loses the `;` ([`literal`] escapes it); and it expands
//! formats in a window's name and directory (`#H` is the host's name,
//! `#{...}` anything), so those have each `#` doubled ([`unformatted`]).
//! Option values and typed keys aren't expanded.

use std::time::Duration;

use super::{
    Focused, LaunchSpec, Launched, Pane, Retype, Runner, RunnerKind, Seen, Sought, Tab, Tabs,
    Typed, WindowChoice,
};
use crate::config::{DefaultsCfg, Text};
use crate::harness::shell_word;
use crate::registry::{Defaults, WindowMode};
use crate::sys::{CommandSpec, Output, Sys};
use crate::{Error, Result};

/// Its name, for messages.
pub const NAME: &str = "tmux";
/// What a [`Seen::Hidden`] session's window shows instead. tmux shows every
/// pane, so it's only a window titled as the session's with the session's
/// terminal not in it (it isn't running).
pub const HIDDEN_VIEW: &str = "its shell";

/// The variables a server yo starts keeps, as a login would have them (see
/// the module's docs); and every `LC_*`, `XDG_*` and `YO_*` but
/// `YO_SESSION_KEY`, so yo's own settings reach the sessions; and where each
/// harness's config is ([`crate::harness::config_vars`]).
const KEEP: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "PATH",
    "TMPDIR",
    "TMUX_TMPDIR",
    "LANG",
    "TERM",
    "SSH_AUTH_SOCK",
    "DISPLAY",
    "__CF_USER_TEXT_ENCODING",
];

/// The pause after typing `clear`, and after a line before its Enter: a TUI
/// reads a fast burst of input as a paste, and in a paste Enter is a line
/// break, not Enter.
const CLEAR_PAUSE: Duration = Duration::from_millis(300);
const ENTER_PAUSE: Duration = Duration::from_millis(500);
/// After ctrl-c, before a command is typed into a reused pane: a long line
/// typed while the shell isn't reading yet can be cut off.
const PROMPT_PAUSE: Duration = Duration::from_secs(1);

/// What [`Tmux::list`] asks for, tab-separated; the title last, since it's
/// anyone's text.
const PANES: &str = "#{pane_tty}\t#{pane_id}\t#{window_id}\t#{session_name}\t#{pane_pid}\t#{@yo-session}\t#{@yo-title}";

/// Its settings: `tmuxSocket` in the config's `defaults`, beaten by
/// `YO_TMUX_SOCKET`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The server to use outside tmux: a socket name (`-L`) or path (`-S`).
    /// `None`: tmux's default.
    pub socket: Option<String>,
}

impl Settings {
    /// From the config's `defaults`, `get` giving each one's environment
    /// variable if set, else the file's value.
    pub fn read(
        d: &DefaultsCfg,
        get: &dyn Fn(&str, &Option<Text>) -> Option<String>,
    ) -> Result<Settings> {
        Ok(Settings {
            socket: get("YO_TMUX_SOCKET", &d.tmux_socket).filter(|s| !s.is_empty()),
        })
    }
}

/// Whether `t` is a window id tmux gives: `@` and digits.
pub fn valid_tab(t: &str) -> bool {
    id_of(t, '@')
}

/// Whether `p` is a pane id tmux gives: `%` and digits.
fn valid_pane(p: &str) -> bool {
    id_of(p, '%')
}

fn id_of(s: &str, sigil: char) -> bool {
    s.len() <= 16
        && s.strip_prefix(sigil)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The tmux pane yo runs in (`TMUX_PANE`), if it runs inside tmux.
pub fn own_pane(sys: &dyn Sys) -> Option<String> {
    sys.env_nonempty("TMUX")?;
    sys.env_nonempty("TMUX_PANE").filter(|p| valid_pane(p))
}

/// What tmux shows of a session: as [`super::seen_plain`]. Every pane is
/// listed, so nothing's hidden in a workgroup.
pub fn seen(tabs: &Tabs, s: &Sought<'_>) -> Seen {
    super::seen_plain(tabs, s)
}

/// Whether a session still has a window. tmux lists every pane, so one
/// whose terminal isn't listed has none.
pub fn tab_of(tabs: Option<&Tabs>, tab: Option<&str>, tty: Option<&str>) -> Tab {
    super::tab_of_plain(tabs, tab, tty).unwrap_or(Tab::Gone)
}

/// For a resume run from the very pane it reuses (`yo _type-in-pane`,
/// detached): waits for that yo (`pid`) to exit, then types `r` once the
/// shell on `tty` is back. Run from that pane, so on its server: needs no
/// settings. `false`: nothing was typed.
pub fn type_when_free(sys: &dyn Sys, pid: u32, tty: &str, r: &Retype) -> bool {
    let t = Tmux {
        settings: Settings::default(),
        window_mode: WindowMode::Tab,
    };
    super::when_free(sys, pid, &|| {
        t.list(sys).is_some_and(|ps| {
            ps.iter()
                .any(|p| p.pane == r.pane && p.tty == tty && t.state(sys, p) == State::Idle)
        })
    }) && t.retype(sys, r)
}

/// `s` as `send-keys -l` types it: a trailing `;` would end the command, so
/// it's sent as `\;`.
pub fn literal(s: &str) -> String {
    match s.strip_suffix(';') {
        Some(head) => format!("{head}\\;"),
        None => s.to_string(),
    }
}

/// `s` as an argument tmux expands as a format (`-n`, `-c`, `-s`,
/// `rename-window`): every `#` doubled, so it's taken as it is; and as
/// [`literal`].
pub fn unformatted(s: &str) -> String {
    literal(&s.replace('#', "##"))
}

/// The tmux session a window group lives in. tmux puts `_` for `.` and `:`
/// in a session's name, so yo does too, to find it again.
fn session_name(group: &str) -> String {
    let n: String = group
        .chars()
        .map(|c| if c == '.' || c == ':' { '_' } else { c })
        .collect();
    if n.is_empty() { "yo".to_string() } else { n }
}

/// A pane, as [`Tmux::list`] gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listed {
    /// `/dev/ttys003`.
    tty: String,
    /// `%12`
    pane: String,
    /// `@3`
    window: String,
    session: String,
    /// The pane's own process: the shell yo types into.
    pid: Option<u32>,
    /// `@yo-session`: the ledger key of the session yo started there.
    key: String,
    /// `@yo-title`, the window's.
    title: String,
}

/// What a pane is doing, as far as typing a command into it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Its shell is in the foreground.
    Idle,
    /// yo itself is, run from that shell: free once yo exits.
    Own,
    Busy,
}

/// Whether `pid` is a shell: by its name (`-zsh` for a login one), a known
/// shell's or `$SHELL`'s.
fn is_shell(sys: &dyn Sys, pid: u32) -> bool {
    const SHELLS: &[&str] = &[
        "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh",
    ];
    let base = |s: &str| {
        s.trim_start_matches('-')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let Some(comm) = sys.procs().comm(pid).map(|c| base(&c)) else {
        return false;
    };
    SHELLS.contains(&comm.as_str()) || sys.env_nonempty("SHELL").is_some_and(|s| base(&s) == comm)
}

/// The settings it runs with, from the registry's defaults.
#[derive(Clone, Debug)]
pub struct Tmux {
    pub settings: Settings,
    pub window_mode: WindowMode,
}

impl Tmux {
    pub fn new(d: &Defaults) -> Tmux {
        Tmux {
            settings: d.runners.tmux.clone(),
            window_mode: d.window_mode,
        }
    }

    /// The server's arguments: `-S` the one yo runs in, else the setting's.
    fn server(&self, sys: &dyn Sys) -> Vec<String> {
        let inside = sys
            .env_nonempty("TMUX")
            .and_then(|t| t.split(',').next().map(str::to_string))
            .filter(|p| !p.is_empty());
        match (inside, &self.settings.socket) {
            (Some(path), _) => vec!["-S".into(), path],
            (None, Some(s)) if s.contains('/') => vec!["-S".into(), s.clone()],
            (None, Some(name)) => vec!["-L".into(), name.clone()],
            (None, None) => Vec::new(),
        }
    }

    fn spec(&self, sys: &dyn Sys, args: &[&str]) -> CommandSpec {
        CommandSpec::new("tmux")
            .args(self.server(sys))
            .args(args.iter().copied())
    }

    /// Runs `tmux` with `args`; `None` when it couldn't be run.
    fn run(&self, sys: &dyn Sys, args: &[&str]) -> Option<Output> {
        sys.cmd().run(&self.spec(sys, args)).ok()
    }

    /// Runs it, and whether it succeeded.
    fn ok(&self, sys: &dyn Sys, args: &[&str]) -> bool {
        self.run(sys, args).is_some_and(|o| o.success())
    }

    /// Every pane on the server. Empty with no server (or no tmux): nothing
    /// runs in tmux. `None`: tmux can't say.
    fn list(&self, sys: &dyn Sys) -> Option<Vec<Listed>> {
        let Some(out) = self.run(sys, &["list-panes", "-a", "-F", PANES]) else {
            return Some(Vec::new());
        };
        if !out.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return (err.contains("no server running") || err.contains("error connecting to"))
                .then(Vec::new);
        }
        Some(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|line| {
                    let mut c = line.splitn(7, '\t');
                    let tty = c.next()?;
                    let pane = c.next()?;
                    let window = c.next()?;
                    let l = Listed {
                        tty: tty.to_string(),
                        pane: pane.to_string(),
                        window: window.to_string(),
                        session: c.next()?.to_string(),
                        pid: c.next().and_then(|p| p.parse().ok()),
                        key: c.next().unwrap_or("").to_string(),
                        title: c.next().unwrap_or("").to_string(),
                    };
                    (tty.starts_with("/dev/") && valid_pane(pane) && valid_tab(window)).then_some(l)
                })
                .collect(),
        )
    }

    /// The pane on terminal `tty`.
    fn on_tty(&self, sys: &dyn Sys, tty: &str) -> Option<Listed> {
        self.list(sys)?.into_iter().find(|p| p.tty == tty)
    }

    /// Only a pane whose own process is still a shell can be free: after
    /// `exec ssh` or `exec su`, the pane's process is in the foreground but
    /// isn't one, and a command typed would run elsewhere.
    fn state(&self, sys: &dyn Sys, p: &Listed) -> State {
        let procs = sys.procs();
        if !p.pid.is_some_and(|pid| is_shell(sys, pid)) {
            return State::Busy;
        }
        match (procs.foreground(&p.tty), p.pid) {
            (Some(f), Some(shell)) if f == shell => State::Idle,
            (Some(f), Some(shell)) if f == sys.pid() && procs.ppid(f) == Some(shell) => State::Own,
            _ => State::Busy,
        }
    }

    /// Types `clear` (if any), `line` and Enter into `pane`, with pauses
    /// between. `false`: tmux refused (the pane is gone).
    fn type_keys(&self, sys: &dyn Sys, pane: &str, clear: &str, line: &str) -> bool {
        if !clear.is_empty() {
            if !self.ok(sys, &["send-keys", "-t", pane, "-l", "--", &literal(clear)]) {
                return false;
            }
            sys.sleep(CLEAR_PAUSE);
        }
        if !self.ok(sys, &["send-keys", "-t", pane, "-l", "--", &literal(line)]) {
            return false;
        }
        sys.sleep(ENTER_PAUSE);
        self.ok(sys, &["send-keys", "-t", pane, "Enter"])
    }

    /// Gives window `w` (and every pane in it) `title`.
    fn title(&self, sys: &dyn Sys, w: &str, title: &str) -> bool {
        self.ok(sys, &["rename-window", "-t", w, "--", &unformatted(title)])
            && self.ok(
                sys,
                &["set-option", "-w", "-t", w, "@yo-title", &literal(title)],
            )
    }

    /// Selects `pane` in its window and session, and has a client show it:
    /// yo's own, inside tmux, else the one used last. `false`: no client is
    /// attached, so nothing shows it until one is.
    fn show(&self, sys: &dyn Sys, pane: &str) -> bool {
        let _ = self.ok(sys, &["select-window", "-t", pane]);
        let _ = self.ok(sys, &["select-pane", "-t", pane]);
        if own_pane(sys).is_some() {
            return self.ok(sys, &["switch-client", "-t", pane]);
        }
        let Some(out) = self
            .run(
                sys,
                &["list-clients", "-F", "#{client_activity}\t#{client_name}"],
            )
            .filter(Output::success)
        else {
            return false;
        };
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let latest = text
            .lines()
            .filter_map(|l| {
                let (at, name) = l.split_once('\t')?;
                Some((at.parse::<u64>().unwrap_or(0), name))
            })
            .max_by_key(|(at, _)| *at);
        latest.is_some_and(|(_, client)| self.ok(sys, &["switch-client", "-c", client, "-t", pane]))
    }

    /// The line that attaches a terminal to `session`, for a message.
    fn attach(&self, sys: &dyn Sys, session: &str) -> String {
        let mut words = vec!["tmux".to_string()];
        words.extend(self.server(sys).iter().map(|w| shell_word(w)));
        words.extend(["attach".into(), "-t".into(), shell_word(session)]);
        words.join(" ")
    }

    /// Starts a tmux session (and the server, if none runs) with a clean
    /// environment (see the module's docs): `name`d, or numbered by tmux.
    fn new_session(
        &self,
        sys: &dyn Sys,
        name: Option<&str>,
        spec: &LaunchSpec,
    ) -> std::io::Result<Output> {
        let mut env = vec!["-i".to_string()];
        let mut names = sys.env_names();
        names.sort();
        let harnesses = crate::harness::config_vars();
        for k in names {
            let keep = KEEP.contains(&k.as_str())
                || harnesses.contains(&k)
                || k.starts_with("LC_")
                || k.starts_with("XDG_")
                || (k.starts_with("YO_") && k != "YO_SESSION_KEY");
            if let Some(v) = sys.env(&k).filter(|_| keep) {
                env.push(format!("{k}={v}"));
            }
        }
        let dir = unformatted(&spec.dir.to_string_lossy());
        let title = unformatted(&spec.title);
        let name = name.map(unformatted);
        let mut args = vec!["new-session", "-d"];
        if let Some(n) = &name {
            args.extend(["-s", n]);
        }
        args.extend(["-n", &title, "-c", &dir, "-P", "-F", OPENED]);
        let cmd = CommandSpec::new("env")
            .args(env)
            .arg("tmux")
            .args(self.server(sys))
            .args(args);
        sys.cmd().run(&cmd)
    }

    /// Opens a window for `spec`: in its group's tmux session, made if it
    /// isn't there, or in a session of its own. Its window, pane and
    /// session.
    fn open(
        &self,
        sys: &dyn Sys,
        spec: &LaunchSpec,
        own: bool,
    ) -> Result<(String, String, String)> {
        let dir = unformatted(&spec.dir.to_string_lossy());
        let title = unformatted(&spec.title);
        let group = session_name(&spec.group);
        let target = format!("={group}:");
        let made = if own {
            self.new_session(sys, None, spec)
        } else {
            let w = self.run(
                sys,
                &[
                    "new-window",
                    "-t",
                    &target,
                    "-n",
                    &title,
                    "-c",
                    &dir,
                    "-P",
                    "-F",
                    OPENED,
                ],
            );
            match w {
                Some(o) if o.success() => Ok(o),
                _ if !self.ok(sys, &["has-session", "-t", &format!("={group}")]) => {
                    self.new_session(sys, Some(&group), spec)
                }
                Some(o) => Ok(o),
                None => Err(std::io::Error::other("tmux couldn't be run")),
            }
        };
        let out = made.map_err(|e| Error::Failed(format!("tmux: {e}")))?;
        if !out.success() {
            return Err(Error::Failed(format!(
                "couldn't open the tmux window: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        let text = out.text();
        let mut c = text.splitn(3, '\t');
        match (c.next(), c.next(), c.next()) {
            (Some(w), Some(p), Some(s)) if valid_tab(w) && valid_pane(p) => {
                Ok((w.to_string(), p.to_string(), s.to_string()))
            }
            _ => Err(Error::Failed(format!(
                "tmux opened a window, but said '{text}' of it"
            ))),
        }
    }

    /// Types `r`'s command into its pane, idle at its shell, and titles and
    /// shows it.
    fn retype(&self, sys: &dyn Sys, r: &Retype) -> bool {
        // ctrl-c abandons anything half typed, which the command would
        // otherwise run with.
        if !self.ok(sys, &["send-keys", "-t", &r.pane, "C-c"]) {
            return false;
        }
        sys.sleep(PROMPT_PAUSE);
        if !self.ok(
            sys,
            &["send-keys", "-t", &r.pane, "-l", "--", &literal(&r.line)],
        ) || !self.ok(sys, &["send-keys", "-t", &r.pane, "Enter"])
        {
            return false;
        }
        let _ = self.title(sys, &r.pane, &r.title);
        let _ = self.show(sys, &r.pane);
        true
    }

    /// Reopens `spec`'s session in a pane it ran in before, if one is still
    /// open and free. `None`: there's none, so it gets a new window.
    fn reuse(&self, sys: &dyn Sys, spec: &LaunchSpec, line: &str) -> Option<Launched> {
        let key = spec.record.as_ref()?;
        let (p, state) = self
            .list(sys)?
            .into_iter()
            .filter(|p| p.key == key.0)
            .map(|p| {
                let s = self.state(sys, &p);
                (p, s)
            })
            .find(|(_, s)| *s != State::Busy)?;
        let r = Retype {
            pane: p.pane.clone(),
            title: spec.title.clone(),
            marker: p.session.clone(),
            line: line.to_string(),
        };
        let here = state == State::Own;
        if here {
            let cmd = CommandSpec::new(sys.exe().to_string_lossy()).args([
                "_type-in-pane".to_string(),
                "--runner=tmux".to_string(),
                // A title may start with a dash.
                "--".to_string(),
                sys.pid().to_string(),
                p.tty,
                r.pane,
                r.title,
                r.marker,
                r.line,
            ]);
            sys.cmd().spawn(&cmd).ok()?;
        } else if !self.retype(sys, &r) {
            return None;
        }
        Some(Launched::Reused {
            here,
            tab: Some(p.window),
        })
    }
}

/// What `-P -F` prints of a window yo opens.
const OPENED: &str = "#{window_id}\t#{pane_id}\t#{session_name}";

impl Runner for Tmux {
    fn kind(&self) -> RunnerKind {
        RunnerKind::Tmux
    }

    fn launch(&self, sys: &dyn Sys, spec: &LaunchSpec) -> Result<Launched> {
        let cd = format!("cd {}", shell_word(&spec.dir.to_string_lossy()));
        // One line, as the iTerm runner types it: lost, nothing runs.
        let run = format!("{cd} && {}", spec.argv.line());
        if spec.reuse
            && let Some(l) = self.reuse(sys, spec, &run)
        {
            return Ok(l);
        }
        let own = match spec.window {
            WindowChoice::Window => true,
            WindowChoice::Tab => false,
            WindowChoice::Config => self.window_mode == WindowMode::Window,
        };
        let (window, pane, session) = self.open(sys, spec, own)?;
        let mut warnings = Vec::new();
        let _ = self.title(sys, &window, &spec.title);
        if let Some(k) = &spec.record {
            let _ = self.ok(sys, &["set-option", "-p", "-t", &pane, "@yo-session", &k.0]);
        }
        let dir = unformatted(&spec.dir.to_string_lossy());
        if !self.ok(sys, &["split-window", "-d", "-h", "-t", &pane, "-c", &dir]) {
            warnings.push("couldn't split a pane for the shell".into());
        }
        if !self.type_keys(sys, &pane, "", &run) {
            return Err(Error::Failed(format!(
                "opened tmux window {window}, but couldn't type the command into it"
            )));
        }
        if !self.show(sys, &pane) {
            warnings.push(format!(
                "no tmux client is attached to show it; see it with: {}",
                self.attach(sys, &session)
            ));
        }
        let opened = format!(
            "{NAME} window '{}' in the '{session}' session (the session in the left pane, shell in right)",
            spec.title
        );
        Ok(Launched::Opened {
            opened,
            warnings,
            tab: Some(window),
        })
    }

    /// Only by its terminal: tmux shows every pane, so a session it doesn't
    /// list isn't in tmux, whatever window was recorded.
    fn focus(
        &self,
        sys: &dyn Sys,
        tty: &str,
        _tab: Option<&str>,
        message: Option<&str>,
    ) -> Result<Focused> {
        let Some(p) = self.on_tty(sys, tty) else {
            return Ok(Focused::NotFound);
        };
        let shown = self.show(sys, &p.pane);
        if let Some(m) = message {
            let _ = self.type_keys(sys, &p.pane, "", m);
        }
        Ok(if shown {
            Focused::Yes
        } else {
            Focused::NoClient {
                attach: self.attach(sys, &p.session),
            }
        })
    }

    fn close_own_tab(&self, sys: &dyn Sys, session: &str, tab: Option<&str>) -> bool {
        let by_pane = valid_pane(session) && self.ok(sys, &["kill-window", "-t", session]);
        if !by_pane && let Some(t) = tab {
            let _ = self.ok(sys, &["kill-window", "-t", t]);
        }
        true
    }

    fn close_tab(&self, sys: &dyn Sys, tab: &str) -> bool {
        let _ = self.ok(sys, &["kill-window", "-t", tab]);
        true
    }

    fn tabs(&self, sys: &dyn Sys) -> Option<Tabs> {
        let mut t = Tabs::default();
        for p in self.list(sys)? {
            t.ttys.push(p.tty.clone());
            if !t.tabs.contains(&p.window) {
                t.tabs.push(p.window.clone());
            }
            t.panes.push(Pane {
                tty: p.tty,
                tab: p.window,
                title: p.title,
            });
        }
        Some(t)
    }

    fn own_tab(&self, sys: &dyn Sys, pane: &str) -> Option<String> {
        let out = self.run(sys, &["display-message", "-p", "-t", pane, "#{window_id}"])?;
        out.success().then(|| out.text()).filter(|w| valid_tab(w))
    }

    fn type_line(&self, sys: &dyn Sys, tty: &str, clear: &str, line: &str) -> Typed {
        match self.on_tty(sys, tty) {
            Some(p) if self.type_keys(sys, &p.pane, clear, line) => Typed::Yes,
            _ => Typed::NotFound,
        }
    }

    fn retitle_own(&self, sys: &dyn Sys, pane: &str, title: &str) -> Result<bool> {
        Ok(self.title(sys, pane, title))
    }

    fn own_title(&self, sys: &dyn Sys, pane: &str) -> Option<String> {
        let out = self.run(sys, &["display-message", "-p", "-t", pane, "#{@yo-title}"])?;
        out.success().then(|| out.text()).filter(|t| !t.is_empty())
    }

    fn mark_own(&self, sys: &dyn Sys, pane: &str, key: &str) {
        let _ = self.ok(sys, &["set-option", "-p", "-t", pane, "@yo-session", key]);
    }
}

#[cfg(test)]
mod tests;
