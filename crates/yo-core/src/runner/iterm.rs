//! The iTerm2 runner: a session in a tab (or a window), with a shell beside
//! it. bash's `launch_session`, `ensure_iterm_profile` and
//! `open_iterm_session`.
//!
//! Its AppleScript and JavaScript are files beside this one, embedded, and
//! run through [`Sys::cmd`] with every value as an argument.
//!
//! # Closing a tab
//!
//! Closing a tab normally ends what runs in it: iTerm keeps the closed
//! session for its undo window ("undo can revive a session that has been
//! closed for up to 5 seconds", a profile setting), then hangs up its
//! terminal, and the shell and claude exit. That holds for a tab closed by
//! script, by `⌘W` or by the window's close button.
//!
//! **Except a workgroup tab closed while it shows CLI.** A workgroup (yo's,
//! or iTerm's Claude Code one) puts a session's chat and a shell (its CLI
//! peer) in one tab,
//! one shown at a time. Closed while CLI shows, iTerm ends only the CLI
//! session; the chat session is never hung up, isn't buried (Session ›
//! Buried Sessions stays empty), and runs on with no tab at all: iTerm and
//! its session server (`iTermServer`) both keep its terminal open, so its
//! login shell and claude stay alive until something signals them. Running
//! `yo down` from the CLI pane is the common way in (found in #35, iTerm
//! 3.7.9).
//!
//! iTerm's AppleScript shows the same thing from the other side: it lists
//! only the member of a workgroup tab that's showing. So yo records each
//! session's tab (`tab.window.id` and `tab.id`, which every member of a tab
//! shares) when it opens it, and looks for that as well as the terminal;
//! and `down` ends its session itself ([`crate::end`]) rather than trust
//! the close to.
//!
//! # yo's workgroup
//!
//! iTerm2's Claude Code integration puts a tab running `claude` into its
//! workgroup with a trigger: one in each profile, on the job's name, naming
//! the workgroup. yo does the same for every harness: `yo setup` adds a
//! workgroup of its own ([`GROUP`]: the session, and a shell as its CLI
//! peer), and the profile yo launches with ([`profile_json`]) drops the
//! workgroup triggers it copies from the Default profile and enters yo's
//! for each harness's program instead. So a Codex tab gets the same shell
//! as a Claude one, and nothing depends on iTerm's integration being set
//! up.
//!
//! The tab's title is the showing member's `user.yoTitle`, which the shell
//! has none of: iTerm creates it with no user variables, and AppleScript
//! can't reach it while it's hidden. With an empty title iTerm falls back to
//! the session's name, so the shell gets a profile of its own
//! ([`shell_profile_json`]) whose name is the session's title, read through
//! `parentSession` (#61; iTerm 3.7.9). It follows `yo title`. Giving the
//! shell a `user.yoTitle` instead would also hide it from `down`, which
//! knows a workgroup's CLI by its having none.
//!
//! Without yo's workgroup, yo splits a pane for the shell. iTerm reads
//! workgroups at launch, so a tab opened after setup adds it but before
//! iTerm restarts gets neither: yo can't tell from the preferences what the
//! running iTerm has loaded, so setup says to restart.
//!
//! The trigger's job name is matched against the `argv[0]` basename of every
//! process from the foreground job up to the login shell. So a wrapper
//! command that runs a harness matches, and one that runs it under another
//! name, or elsewhere (ssh, a container), doesn't (#65; checked in iTerm
//! 3.7.9).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::{
    Focused, LaunchSpec, Launched, Pane, Retype, Runner, RunnerKind, Seen, Sought, Tab, Tabs,
    Typed, WindowChoice,
};
use crate::config::{DefaultsCfg, Text};
use crate::harness::shell_word;
use crate::ojson::OValue;
use crate::plan::Note;
use crate::registry::{Defaults, WindowMode, bad};
use crate::sys::{CommandSpec, Sys};
use crate::{Error, Result};

/// Its name, for messages.
pub const NAME: &str = "iTerm2";
/// What a hidden session's tab shows instead: its workgroup's CLI.
pub const HIDDEN_VIEW: &str = "iTerm's CLI view";
/// How a session runs on with no tab (see "Closing a tab" above).
pub const TABLESS_WHY: &str = "iTerm can leave a chat running when\nits tab is closed showing CLI";
/// iTerm's undo window: a closed tab's session still runs for 5 seconds by
/// default, and may be brought back. With some to spare, since its end
/// isn't seen from outside.
pub const UNDO_WINDOW: Duration = Duration::from_secs(5);

const PREFS: &str = include_str!("iterm/prefs.js");
const OPEN: &str = include_str!("iterm/open.applescript");
const RETITLE: &str = include_str!("iterm/retitle.applescript");
const FOCUS: &str = include_str!("iterm/focus.applescript");
const TITLE: &str = include_str!("iterm/title.applescript");
const OWN_TITLE: &str = include_str!("iterm/own_title.applescript");
const RESYNC: &str = include_str!("iterm/resync.applescript");
const CLOSE: &str = include_str!("iterm/close.applescript");
const TABS: &str = include_str!("iterm/tabs.applescript");
const OWN_TAB: &str = include_str!("iterm/own_tab.applescript");
const TYPE: &str = include_str!("iterm/type.applescript");
const FIND_PANE: &str = include_str!("iterm/find_pane.applescript");
const REUSE: &str = include_str!("iterm/reuse.applescript");
const MARK: &str = include_str!("iterm/mark.applescript");

/// How often, and how long, [`type_when_free`] waits for the yo
/// that asked for it to exit (`resume-all` may sit at a question).
const OWN_POLL: Duration = Duration::from_millis(200);
const OWN_WAIT: Duration = Duration::from_secs(600);
/// How long its shell then gets to be back at its prompt.
const PROMPT_WAIT: Duration = Duration::from_secs(5);

/// A pane yo marked as a session's.
struct Marked {
    /// iTerm's unique id for it.
    id: String,
    /// `/dev/ttys003`.
    tty: String,
    tab: Option<String>,
}

/// What a pane is doing, as far as typing a command into it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PaneState {
    /// Its login shell is in the foreground.
    Idle,
    /// yo itself is, run from that shell: free once yo exits.
    Own,
    Busy,
}

/// Whether `pid` is a login shell: named as one (`-zsh`), under `login`.
/// A shell under `su`, `ssh` or another shell is none.
fn login_shell(sys: &dyn Sys, pid: u32) -> bool {
    let procs = sys.procs();
    procs.command(pid).is_some_and(|c| c.starts_with('-'))
        && procs
            .ppid(pid)
            .and_then(|p| procs.command(p))
            .and_then(|c| c.split_whitespace().next().map(str::to_string))
            .is_some_and(|c| c.rsplit('/').next() == Some("login"))
}

fn pane_state(sys: &dyn Sys, tty: &str) -> PaneState {
    let procs = sys.procs();
    match procs.foreground(tty) {
        Some(p) if login_shell(sys, p) => PaneState::Idle,
        Some(p) if p == sys.pid() && procs.ppid(p).is_some_and(|s| login_shell(sys, s)) => {
            PaneState::Own
        }
        _ => PaneState::Busy,
    }
}

/// The panes marked as `key`'s. Only while iTerm runs (asking would start
/// it).
fn marked(sys: &dyn Sys, key: &str) -> Vec<Marked> {
    if !running(sys) {
        return Vec::new();
    }
    let Ok(out) = sys.cmd().run(&script(FIND_PANE, &[key])) else {
        return Vec::new();
    };
    if !out.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let id = cols.next()?;
            let tty = cols.next()?;
            let tab = cols.next().unwrap_or("");
            (!id.is_empty() && tty.starts_with("/dev/")).then(|| Marked {
                id: id.to_string(),
                tty: tty.to_string(),
                tab: Some(tab.to_string()).filter(|t| valid_tab(t)),
            })
        })
        .collect()
}

/// Types `r` into its pane, and keeps its title there.
fn retype(sys: &dyn Sys, r: &Retype) -> bool {
    let typed = sys
        .cmd()
        .run(&script(REUSE, &[&r.pane, &r.title, &r.marker, &r.line]))
        .is_ok_and(|o| o.success() && o.text() == "ok");
    if typed {
        hold_title(sys, &r.title);
    }
    typed
}

/// Puts `title` back as the session's name when Claude Code's workgroup
/// renames it, for a while, detached.
fn hold_title(sys: &dyn Sys, title: &str) {
    let _ = sys.cmd().spawn(&script(RETITLE, &[title]));
}

/// `osascript -` with `script` on stdin and `args` after it.
fn script(script: &str, args: &[&str]) -> CommandSpec {
    CommandSpec {
        stdin: Some(script.as_bytes().to_vec()),
        ..CommandSpec::new("osascript")
            .arg("-")
            .args(args.iter().copied())
    }
}

/// Whether `t` looks like a tab iTerm gives: `<window id>/<tab id>`, of
/// letters, digits and `-`. It reaches osascript only as an argument.
pub fn valid_tab(t: &str) -> bool {
    t.len() <= 128
        && t.split_once('/').is_some_and(|(w, n)| {
            !w.is_empty()
                && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !n.is_empty()
                && n.chars().all(|c| c.is_ascii_digit())
        })
}

/// The iTerm session yo runs in (`ITERM_SESSION_ID`), if any.
pub fn own_pane(sys: &dyn Sys) -> Option<String> {
    sys.env_nonempty("ITERM_SESSION_ID")
}

/// The session's unique id out of `ITERM_SESSION_ID` (`w0t1p0:<uuid>`).
pub fn own_session(iterm_session_id: &str) -> &str {
    iterm_session_id
        .split_once(':')
        .map_or(iterm_session_id, |(_, id)| id)
}

/// What iTerm shows of a session: as [`super::seen_plain`], and hidden
/// where it could be, in a workgroup tab showing CLI. AppleScript lists
/// only the showing member of a workgroup tab, so a session in one showing
/// its CLI has its terminal shown nowhere; the CLI has no yo title (iTerm
/// creates it with no user variables). After a restart, an old tab id may
/// be another session's, showing another title.
pub fn seen(tabs: &Tabs, s: &Sought<'_>) -> Seen {
    match super::seen_plain(tabs, s) {
        Seen::Unconfirmed => {
            let peer = tabs.panes.iter().any(|p| {
                p.tab == s.tab && (p.title.is_empty() || s.title == Some(p.title.as_str()))
            });
            let nowhere = s.tty.is_some_and(|t| !tabs.ttys.iter().any(|x| x == t));
            if peer && nowhere {
                Seen::Hidden
            } else {
                Seen::Unconfirmed
            }
        }
        seen => seen,
    }
}

/// Whether a session still has a tab: as any runner says, and else, with
/// no tab recorded and its terminal not shown, yo can't say: it may be the
/// hidden member of a workgroup tab.
pub fn tab_of(tabs: Option<&Tabs>, tab: Option<&str>, tty: Option<&str>) -> Tab {
    super::tab_of_plain(tabs, tab, tty).unwrap_or(Tab::Unknown)
}

/// For a resume run from the very pane it reuses (`yo _type-in-pane`,
/// detached): waits for that yo (`pid`) to exit, then types `r` once the
/// shell on `tty` is back. Typed while yo ran, the line would sit in the
/// terminal's input, which cuts long lines off and which yo's own
/// questions read. `false`: nothing was typed.
fn type_when_free(sys: &dyn Sys, pid: u32, tty: &str, r: &Retype) -> bool {
    let mut waited = Duration::ZERO;
    while sys.procs().comm(pid).is_some() {
        if waited >= OWN_WAIT {
            return false;
        }
        sys.sleep(OWN_POLL);
        waited += OWN_POLL;
    }
    let mut waited = Duration::ZERO;
    loop {
        // The shell may still be running its prompt's hooks.
        sys.sleep(OWN_POLL);
        waited += OWN_POLL;
        if pane_state(sys, tty) == PaneState::Idle {
            return retype(sys, r);
        }
        if waited >= PROMPT_WAIT {
            return false;
        }
    }
}

impl Iterm {
    /// Reopens `spec`'s session in a pane it ran in before, if one is
    /// still open and free. `None`: there's none, so it gets a new tab.
    fn reuse(&self, sys: &dyn Sys, spec: &LaunchSpec, line: &str) -> Option<Launched> {
        let key = spec.record.as_ref()?;
        let (pane, state) = marked(sys, &key.0)
            .into_iter()
            .map(|m| {
                let state = pane_state(sys, &m.tty);
                (m, state)
            })
            .find(|(_, state)| *state != PaneState::Busy)?;
        let r = Retype {
            pane: pane.id,
            title: spec.title.clone(),
            marker: format!("yo:{}", spec.group),
            line: line.to_string(),
        };
        let here = state == PaneState::Own;
        if here {
            let cmd = CommandSpec::new(sys.exe().to_string_lossy()).args([
                "_type-in-pane".to_string(),
                "--runner=iterm".to_string(),
                // A title may start with a dash.
                "--".to_string(),
                sys.pid().to_string(),
                pane.tty,
                r.pane,
                r.title,
                r.marker,
                r.line,
            ]);
            sys.cmd().spawn(&cmd).ok()?;
        } else if !retype(sys, &r) {
            return None;
        }
        Some(Launched::Reused {
            here,
            tab: pane.tab,
        })
    }
}

/// How its tabs are laid out: a shell beside the session, as yo's
/// workgroup's peer or a split pane (`YO_LAYOUT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Auto,
    Split,
    Workgroup,
}

/// Its settings: `layout`, `winWidth`, `winHeight` and `itermProfile` in
/// the config's `defaults`, each beaten by its environment variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `YO_LAYOUT`
    pub layout: Layout,
    /// `YO_WIN_WIDTH`, `YO_WIN_HEIGHT`: a new window's size, in pixels.
    pub width: String,
    pub height: String,
    /// `YO_ITERM_PROFILE`: the title-locking profile yo keeps.
    pub profile: String,
}

impl Settings {
    /// From the config's `defaults`, `get` giving each one's environment
    /// variable if set, else the file's value.
    pub fn read(
        d: &DefaultsCfg,
        get: &dyn Fn(&str, &Option<Text>) -> Option<String>,
    ) -> Result<Settings> {
        let or = |v: Option<String>, dflt: &str| -> String {
            v.filter(|s| !s.is_empty())
                .unwrap_or_else(|| dflt.to_string())
        };
        let layout = match or(get("YO_LAYOUT", &d.layout), "auto").as_str() {
            "auto" => Layout::Auto,
            "split" => Layout::Split,
            "workgroup" => Layout::Workgroup,
            other => return Err(bad("YO_LAYOUT", "'auto', 'split' or 'workgroup'", other)),
        };
        Ok(Settings {
            layout,
            width: or(get("YO_WIN_WIDTH", &d.win_width), "1403"),
            height: or(get("YO_WIN_HEIGHT", &d.win_height), "824"),
            profile: or(get("YO_ITERM_PROFILE", &d.iterm_profile), "worksesh"),
        })
    }
}

/// The settings it runs with, from the registry's defaults.
#[derive(Clone, Debug)]
pub struct Iterm {
    /// The title-locking profile yo keeps (`YO_ITERM_PROFILE`).
    pub profile: String,
    pub layout: Layout,
    pub window_mode: WindowMode,
    pub width: String,
    pub height: String,
    /// The programs whose tabs enter yo's workgroup (every harness's).
    pub jobs: Vec<String>,
}

impl Iterm {
    pub fn new(d: &Defaults) -> Iterm {
        let s = &d.runners.iterm;
        Iterm {
            profile: s.profile.clone(),
            layout: s.layout,
            window_mode: d.window_mode,
            width: s.width.clone(),
            height: s.height.clone(),
            jobs: crate::harness::programs(),
        }
    }
}

/// What iTerm's preferences say, for a launch.
#[derive(Debug, Default)]
struct Prefs {
    default: Option<Value>,
    /// yo's workgroup is there, with a terminal peer.
    peer: bool,
    /// The workgroups, as iTerm keeps them (JSON).
    workgroups: Option<String>,
    /// iTerm has no workgroups yet (rather than ones that couldn't be read).
    no_workgroups: bool,
    screen: Option<(u64, u64)>,
}

fn prefs(sys: &dyn Sys) -> Prefs {
    let spec = CommandSpec {
        stdin: Some(PREFS.as_bytes().to_vec()),
        ..CommandSpec::new("osascript").args(["-l", "JavaScript", "-"])
    };
    let Some(v) = sys
        .cmd()
        .run(&spec)
        .ok()
        .filter(|o| o.success())
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
    else {
        return Prefs::default();
    };
    let screen = v
        .get("screen")
        .and_then(Value::as_array)
        .and_then(|a| Some((a.first()?.as_u64()?, a.get(1)?.as_u64()?)));
    Prefs {
        default: v.get("default").filter(|d| d.is_object()).cloned(),
        peer: v.get("peer").and_then(Value::as_bool).unwrap_or(false),
        workgroups: v
            .get("workgroups")
            .and_then(Value::as_str)
            .map(str::to_string),
        no_workgroups: v.get("noWorkgroups").and_then(Value::as_bool) == Some(true),
        screen,
    }
}

/// yo's workgroup in iTerm2: its id, and its main session's.
pub const GROUP: &str = "yo";
const MAIN: &str = "yo.main";

/// The profile of the workgroup's shell: its id, which the workgroup names
/// (so it doesn't follow `YO_ITERM_PROFILE`), the file it's in, and its
/// name, which iTerm reads as the session's (#61).
const SHELL_GUID: &str = "yo-shell-dynamic-profile";
const SHELL_FILE: &str = "yo-shell";
const SHELL_NAME: &str = r"\(parentSession.user.yoTitle)";

/// yo's workgroup in iTerm2's preferences, for `yo setup`: the workgroups
/// as they are (`old`), and as they'd be with yo's added or taken out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Group {
    /// There: as setup added it, or as someone changed it since.
    /// `with`: it has a shell with no profile of its own, as setup added it
    /// before #61; these are the workgroups with yo's given to it.
    Present {
        old: String,
        without: String,
        with: Option<String>,
    },
    Missing {
        old: String,
        with: String,
    },
    /// iTerm2's preferences couldn't be read (it isn't installed, or has
    /// never run), or its workgroups aren't the JSON list expected.
    Unreadable,
}

/// Where yo's workgroup stands, a new one having a terminal peer named
/// `peer` beside the session.
pub fn group(sys: &dyn Sys, peer: &str) -> Group {
    let p = prefs(sys);
    let old = match p.workgroups {
        Some(raw) => raw,
        // iTerm is there and has no workgroups yet. Any other missing value
        // couldn't be read, and writing over it would lose it.
        None if p.no_workgroups && p.default.is_some() => "[]".to_string(),
        None => return Group::Unreadable,
    };
    let Ok(OValue::Array(mut list)) = OValue::parse(&old) else {
        return Group::Unreadable;
    };
    let ours =
        |g: &OValue| matches!(g.get("uniqueIdentifier"), Some(OValue::String(s)) if s == GROUP);
    if list.iter().any(ours) {
        let mut with = list.clone();
        let mut changed = false;
        for g in with.iter_mut().filter(|g| ours(g)) {
            changed |= give_shells_the_profile(g);
        }
        let with = changed.then(|| OValue::Array(with).to_compact());
        list.retain(|g| !ours(g));
        return Group::Present {
            old,
            without: OValue::Array(list).to_compact(),
            with,
        };
    }
    let s = |v: &str| OValue::String(v.to_string());
    let obj = |kv: Vec<(&str, OValue)>| {
        OValue::Object(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    };
    let tool = |k: &str| obj(vec![("kind", s(k))]);
    let member = |id: String, kind: &str, name: &str, tools: Vec<OValue>| {
        obj(vec![
            ("uniqueIdentifier", OValue::String(id)),
            ("kind", tool(kind)),
            ("displayName", s(name)),
            ("mode", s("regular")),
            ("command", s("")),
            ("perFileCommand", s("")),
            ("urlString", s("")),
            ("toolbarItems", OValue::Array(tools)),
        ])
    };
    let main = member(
        MAIN.into(),
        "root",
        "Chat",
        vec![tool("modeSwitcher"), tool("gitStatus")],
    );
    let OValue::Object(mut shell) = member(
        sys.new_session_id().to_uppercase(),
        "peer",
        peer,
        vec![tool("modeSwitcher")],
    ) else {
        unreachable!()
    };
    shell.push(("parentID".into(), s(MAIN)));
    shell.push(("profileGUID".into(), s(SHELL_GUID)));
    list.push(obj(vec![
        ("uniqueIdentifier", s(GROUP)),
        ("name", s("yo")),
        ("sessions", OValue::Array(vec![main, OValue::Object(shell)])),
    ]));
    Group::Missing {
        old,
        with: OValue::Array(list).to_compact(),
    }
}

/// Gives `group`'s shells (peers running no command and showing no page)
/// that have no profile the shell's. A profile someone chose stays. Whether
/// any was given.
fn give_shells_the_profile(group: &mut OValue) -> bool {
    let Some(OValue::Array(members)) = group.get_mut("sessions") else {
        return false;
    };
    let mut changed = false;
    for m in members {
        let unset = |k: &str| match m.get(k) {
            None | Some(OValue::Null) => true,
            Some(OValue::String(v)) => v.is_empty(),
            Some(_) => false,
        };
        let is = |v: Option<&OValue>, want: &str| matches!(v, Some(OValue::String(s)) if s == want);
        let shell = is(m.get("kind").and_then(|k| k.get("kind")), "peer")
            && (unset("mode") || is(m.get("mode"), "regular"))
            && unset("command")
            && unset("urlString");
        if shell && unset("profileGUID") {
            changed |= m.insert("profileGUID", OValue::String(SHELL_GUID.into()));
        }
    }
    changed
}

/// The name of the shell beside the session in yo's workgroup.
const PEER_NAME: &str = "CLI";

/// What `yo setup` does to yo's workgroup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupStep {
    /// Changes it (adding one has a terminal peer named `peer`), saving
    /// the workgroups as they were to `backup`.
    Workgroup {
        change: GroupChange,
        peer: String,
        old: String,
        new: String,
        backup: PathBuf,
        /// iTerm2 is running, so it sees the change after a restart.
        running: bool,
    },
    /// It's there already.
    Present,
}

/// What a [`SetupStep::Workgroup`] does to yo's workgroup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupChange {
    Add,
    /// Gives its terminal peer yo's profile (#61).
    Update,
    Remove,
}

/// yo's workgroup, added or (`uninstall`) taken out, the workgroups as
/// they were saved in `backups` (named for `stamp`).
pub fn setup(
    sys: &dyn Sys,
    uninstall: bool,
    backups: &Path,
    stamp: &str,
    notes: &mut Vec<Note>,
) -> Vec<SetupStep> {
    let step = |change: GroupChange, old: String, new: String| SetupStep::Workgroup {
        change,
        peer: PEER_NAME.into(),
        old,
        new,
        backup: backups.join(format!("iterm-workgroups.bak-{stamp}.json")),
        running: running(sys),
    };
    match (group(sys, PEER_NAME), uninstall) {
        (Group::Present { old, without, .. }, true) => {
            vec![step(GroupChange::Remove, old, without)]
        }
        (
            Group::Present {
                old,
                with: Some(with),
                ..
            },
            false,
        ) => vec![step(GroupChange::Update, old, with)],
        (Group::Present { .. }, false) => vec![SetupStep::Present],
        (Group::Missing { old, with }, false) => vec![step(GroupChange::Add, old, with)],
        (Group::Unreadable, false) => {
            notes.push(Note::Warn(
                "couldn't read iTerm2's workgroups, so yo's wasn't added (yo splits a pane for \
                 the shell instead); open iTerm2 once and run yo setup again"
                    .into(),
            ));
            vec![]
        }
        (_, true) => vec![],
    }
}

impl SetupStep {
    /// The step as setup lists it.
    pub fn said(&self) -> super::SetupSaid {
        let what = format!("{NAME} workgroup '{GROUP}'");
        match self {
            SetupStep::Workgroup {
                change,
                peer,
                backup,
                running,
                ..
            } => super::SetupSaid {
                verb: match change {
                    GroupChange::Add => "add",
                    GroupChange::Update => "update",
                    GroupChange::Remove => "rm",
                },
                what: match change {
                    GroupChange::Add => format!("{what} (the session, and a shell as '{peer}')"),
                    GroupChange::Update => format!("{what} (the tab keeps its title on the shell)"),
                    GroupChange::Remove => what,
                },
                saved: Some(("the workgroups as they were", backup.clone())),
                after: running.then_some(
                    "iTerm2 is running: it sees this after its next restart. Don't\nedit workgroups in iTerm2's settings until then, or it's overwritten.",
                ),
            },
            SetupStep::Present => super::SetupSaid {
                verb: "ok",
                what,
                saved: None,
                after: None,
            },
        }
    }

    pub fn apply(&self, sys: &dyn Sys) -> Result<()> {
        match self {
            SetupStep::Workgroup {
                old, new, backup, ..
            } => {
                crate::write_atomic(backup, old.as_bytes())?;
                write_workgroups(sys, new)
            }
            SetupStep::Present => Ok(()),
        }
    }
}

/// Writes iTerm2's workgroups. iTerm reads them at launch, so a running
/// iTerm2 sees them after its next restart (and writes its own copy back
/// if they're edited in its settings before then).
pub fn write_workgroups(sys: &dyn Sys, json: &str) -> Result<()> {
    let hex: String = json.bytes().map(|b| format!("{b:02x}")).collect();
    let spec = CommandSpec::new("defaults").args([
        "write",
        "com.googlecode.iterm2",
        "Workgroups",
        "-data",
        &hex,
    ]);
    match sys.cmd().run(&spec) {
        Ok(o) if o.success() => Ok(()),
        Ok(o) => Err(Error::Failed(format!(
            "defaults write failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))),
        Err(e) => Err(Error::Failed(format!("couldn't run defaults: {e}"))),
    }
}

/// Whether iTerm2 is running. `-a`: BSD pgrep leaves out its own
/// ancestors, and run in an iTerm tab, iTerm2 is one of them.
pub fn running(sys: &dyn Sys) -> bool {
    sys.cmd()
        .run(&CommandSpec::new("pgrep").args(["-axq", "iTerm2"]))
        .is_ok_and(|o| o.success())
}

/// The dynamic profile: a copy of the Default profile that ignores titles
/// apps set (claude sets one unconditionally), with the tab title pinned to
/// `user.yoTitle`, and whose workgroup triggers put a tab running any of
/// `jobs` in yo's workgroup (and take it out when the job ends) in place of
/// the ones it copied. Keys sorted and two-space indents, as bash wrote it.
fn profile_json(default: &Value, name: &str, jobs: &[String]) -> String {
    dynamic_profile(default, name, &format!("{name}-dynamic-profile"), jobs)
}

/// The profile of the workgroup's shell: the session's, but named for the
/// session's title (see the module doc) and entering no workgroup.
fn shell_profile_json(default: &Value) -> String {
    dynamic_profile(default, SHELL_NAME, SHELL_GUID, &[])
}

fn dynamic_profile(default: &Value, name: &str, guid: &str, jobs: &[String]) -> String {
    const ENTER: &str = "iTermEnterWorkgroupTrigger";
    const EXIT: &str = "iTermExitWorkgroupTrigger";
    // As iTerm's Claude Code integration writes its own (113: the job
    // started; 114: it ended, only for the job leading the session).
    let trigger = |action: &str, on: u64, job: &str, group: &str| {
        let mut when = json!({ "jobName": job });
        if action == EXIT {
            when["leaderOnly"] = json!(true);
        }
        json!({
            "action": action,
            "matchType": on,
            "eventParams": when,
            "parameter": group,
            "regex": "",
            "contentregex": "",
            "partial": false,
            "disabled": false,
        })
    };
    let mut p = default.clone();
    if let Some(o) = p.as_object_mut() {
        let workgroup =
            |t: &Value| matches!(t.get("action").and_then(Value::as_str), Some(ENTER | EXIT));
        let mut triggers: Vec<Value> = o
            .get("Triggers")
            .and_then(Value::as_array)
            .map(|ts| ts.iter().filter(|t| !workgroup(t)).cloned().collect())
            .unwrap_or_default();
        for job in jobs {
            triggers.push(trigger(ENTER, 113, job, GROUP));
            triggers.push(trigger(EXIT, 114, job, ""));
        }
        o.insert("Triggers".into(), Value::Array(triggers));
        o.insert("Name".into(), json!(name));
        o.insert("Guid".into(), json!(guid));
        o.insert("Allow Title Setting".into(), json!(false));
        o.insert("Title Components".into(), json!(1));
        o.insert("Use Custom Tab Title".into(), json!(true));
        o.insert(
            "Custom Tab Title".into(),
            json!("\\(currentSession.user.yoTitle)"),
        );
    }
    serde_json::to_string_pretty(&json!({ "Profiles": [p] })).unwrap_or_default()
}

/// A dynamic profile's file, `name.json`.
fn profile_path(sys: &dyn Sys, name: &str) -> PathBuf {
    sys.home()
        .join("Library/Application Support/iTerm2/DynamicProfiles")
        .join(format!("{name}.json"))
}

/// Writes `content` to `path` if it differs. `Some(true)`: written.
fn write_profile(path: &Path, content: &str) -> Option<bool> {
    if std::fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Some(false);
    }
    crate::write_atomic(path, content.as_bytes()).ok()?;
    Some(true)
}

impl Iterm {
    /// Writes the profiles (the session's, and the workgroup shell's) when
    /// they changed, and gives iTerm a moment to load them. `None`: no
    /// Default profile to copy, so the default profile is used (and claude
    /// may overwrite the title).
    fn ensure_profile(&self, sys: &dyn Sys, p: &Prefs) -> Option<String> {
        let default = p.default.as_ref()?;
        let session = write_profile(
            &profile_path(sys, &self.profile),
            &profile_json(default, &self.profile, &self.jobs),
        );
        // Best effort: without it the shell's tab reads "Chat".
        let shell = write_profile(&profile_path(sys, SHELL_FILE), &shell_profile_json(default));
        if session == Some(true) || shell == Some(true) {
            sys.sleep(Duration::from_millis(1500));
        }
        session.map(|_| self.profile.clone())
    }
}

impl Runner for Iterm {
    fn kind(&self) -> RunnerKind {
        RunnerKind::Iterm
    }

    fn launch(&self, sys: &dyn Sys, spec: &LaunchSpec) -> Result<Launched> {
        let p = prefs(sys);
        let mut warnings = Vec::new();
        let profile = self.ensure_profile(sys, &p).unwrap_or_else(|| {
            warnings.push(format!(
                "couldn't build the '{}' profile; using default (title may be overwritten by the session)",
                self.profile
            ));
            String::new()
        });
        let new_window = match spec.window {
            WindowChoice::Window => true,
            WindowChoice::Tab => false,
            WindowChoice::Config => self.window_mode == WindowMode::Window,
        };
        // The workgroup's peer is the shell, once it's there.
        let split = match self.layout {
            Layout::Split => true,
            Layout::Auto => !p.peer,
            Layout::Workgroup if p.peer => false,
            Layout::Workgroup => {
                warnings.push(
                    "layout is 'workgroup', but iTerm2 has no yo workgroup with a terminal \
                     peer (run yo setup, then restart iTerm2); splitting a pane for the shell"
                        .into(),
                );
                true
            }
        };
        let (w, h) = p.screen.unwrap_or((0, 0));
        // Typed into a shell that may still be starting, which can drop
        // what's typed before it's ready (#64). So the session's pane gets
        // one line, the cd and the command together: lost, nothing runs,
        // rather than the command in the profile's directory. The split
        // pane is only a shell, so it gets the cd alone.
        let cd = format!("cd {}", shell_word(&spec.dir.to_string_lossy()));
        let run = format!("{cd} && {}", spec.argv.line());
        if spec.reuse
            && let Some(l) = self.reuse(sys, spec, &run)
        {
            return Ok(l);
        }
        let marker = format!("yo:{}", spec.group);
        let args = [
            "-".to_string(),
            spec.title.clone(),
            profile,
            cd,
            run,
            self.width.clone(),
            self.height.clone(),
            w.to_string(),
            h.to_string(),
            marker,
            u8::from(new_window).to_string(),
            u8::from(split).to_string(),
            spec.record
                .as_ref()
                .map(|k| k.0.clone())
                .unwrap_or_default(),
        ];
        let open = CommandSpec {
            stdin: Some(OPEN.as_bytes().to_vec()),
            ..CommandSpec::new("osascript").args(args)
        };
        let out = sys
            .cmd()
            .run(&open)
            .map_err(|e| Error::Failed(format!("osascript: {e}")))?;
        if !out.success() {
            return Err(Error::Failed(format!(
                "couldn't open the iTerm2 session: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        let retitle = CommandSpec {
            stdin: Some(RETITLE.as_bytes().to_vec()),
            ..CommandSpec::new("osascript").args(["-".to_string(), spec.title.clone()])
        };
        // Best effort: without it, Session Status may read "Chat".
        let _ = sys.cmd().spawn(&retitle);
        let tab = Some(out.text()).filter(|t| valid_tab(t));
        let panes = if split {
            "the session in left pane, shell in right"
        } else {
            "the session alone; the shell is the workgroup's terminal peer"
        };
        let opened = if new_window {
            format!("{NAME} window '{}' ({panes})", spec.title)
        } else {
            format!(
                "{NAME} tab '{}' in the '{}' window ({panes})",
                spec.title, spec.group
            )
        };
        Ok(Launched::Opened {
            opened,
            warnings,
            tab,
        })
    }

    fn focus(
        &self,
        sys: &dyn Sys,
        tty: &str,
        tab: Option<&str>,
        message: Option<&str>,
    ) -> Result<Focused> {
        let spec = CommandSpec {
            stdin: Some(FOCUS.as_bytes().to_vec()),
            ..CommandSpec::new("osascript").args([
                "-".to_string(),
                tty.to_string(),
                message.unwrap_or("").to_string(),
                tab.unwrap_or("").to_string(),
            ])
        };
        let said = sys
            .cmd()
            .run(&spec)
            .ok()
            .filter(|o| o.success())
            .map(|o| o.text());
        Ok(match said.as_deref() {
            Some("found") => Focused::Yes,
            Some("tab") => Focused::TabOnly,
            _ => Focused::NotFound,
        })
    }

    /// Errors are ignored: closing the tab also kills osascript itself.
    fn close_own_tab(&self, sys: &dyn Sys, session: &str, tab: Option<&str>) -> bool {
        let _ = sys
            .cmd()
            .run(&script(CLOSE, &[own_session(session), tab.unwrap_or("")]));
        true
    }

    /// By the tab alone: no session's unique id is empty, so the script
    /// goes straight to the tab yo recorded.
    fn close_tab(&self, sys: &dyn Sys, tab: &str) -> bool {
        let _ = sys.cmd().run(&script(CLOSE, &["", tab]));
        true
    }

    /// The tab of session `id` (`ITERM_SESSION_ID`), if iTerm shows it.
    fn own_tab(&self, sys: &dyn Sys, id: &str) -> Option<String> {
        let out = sys.cmd().run(&script(OWN_TAB, &[own_session(id)])).ok()?;
        out.success().then(|| out.text()).filter(|t| valid_tab(t))
    }

    fn retitle_own(&self, sys: &dyn Sys, id: &str, title: &str) -> Result<bool> {
        let out = sys
            .cmd()
            .run(&script(TITLE, &[own_session(id), title]))
            .map_err(|e| Error::Failed(format!("osascript: {e}")))?;
        Ok(out.success() && out.text() == "ok")
    }

    /// Puts `title` back as the session's name when Claude Code's workgroup
    /// renames it.
    fn hold_title(&self, sys: &dyn Sys, title: &str) {
        hold_title(sys, title);
    }

    fn own_title(&self, sys: &dyn Sys, id: &str) -> Option<String> {
        let out = sys.cmd().run(&script(OWN_TITLE, &[own_session(id)])).ok()?;
        out.success().then(|| out.text()).filter(|t| !t.is_empty())
    }

    fn mark_own(&self, sys: &dyn Sys, id: &str, key: &str) {
        let _ = sys.cmd().run(&script(MARK, &[own_session(id), key]));
    }

    fn resync_titles(&self, sys: &dyn Sys) {
        let _ = sys.cmd().run(&script(RESYNC, &[]));
    }

    fn type_when_free(&self, sys: &dyn Sys, pid: u32, tty: &str, r: &Retype) -> bool {
        type_when_free(sys, pid, tty, r)
    }

    fn type_line(&self, sys: &dyn Sys, tty: &str, clear: &str, line: &str) -> Typed {
        let said = sys
            .cmd()
            .run(&script(TYPE, &[tty, clear, line]))
            .ok()
            .filter(|o| o.success())
            .map(|o| o.text());
        match said.as_deref() {
            Some("typed") => Typed::Yes,
            _ => Typed::NotFound,
        }
    }

    /// Only while iTerm runs (asking it would start it); with it not
    /// running, nothing has a tab.
    fn tabs(&self, sys: &dyn Sys) -> Option<Tabs> {
        if !running(sys) {
            return Some(Tabs::default());
        }
        let out = sys.cmd().run(&script(TABS, &[])).ok()?;
        if !out.success() {
            return None;
        }
        let mut t = Tabs::default();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut cols = line.splitn(3, '\t');
            let tty = cols.next().unwrap_or("");
            let tab = cols.next().unwrap_or("");
            let title = cols.next().unwrap_or("");
            let tty = if tty.starts_with("/dev/") { tty } else { "" };
            let tab = if valid_tab(tab) { tab } else { "" };
            if !tty.is_empty() {
                t.ttys.push(tty.to_string());
            }
            if !tab.is_empty() {
                t.tabs.push(tab.to_string());
            }
            if !tty.is_empty() || !tab.is_empty() {
                t.panes.push(Pane {
                    tty: tty.to_string(),
                    tab: tab.to_string(),
                    title: title.to_string(),
                });
            }
        }
        Some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeSys, TempDir, ok};
    use crate::harness::Argv;

    fn iterm(layout: Layout) -> Iterm {
        Iterm {
            profile: "worksesh".into(),
            layout,
            window_mode: WindowMode::Tab,
            width: "1403".into(),
            height: "824".into(),
            jobs: vec!["claude".into(), "codex".into()],
        }
    }

    fn spec(window: WindowChoice) -> LaunchSpec {
        LaunchSpec {
            dir: "/w/a b".into(),
            title: "[api] it's \"x\"".into(),
            argv: Argv {
                env: vec![],
                command: "claude".into(),
                args: vec!["--name".into(), "n".into()],
            },
            window,
            runner: RunnerKind::Iterm,
            group: "yo".into(),
            record: None,
            reuse: false,
        }
    }

    fn answer_prefs(sys: &FakeSys, json: &str) {
        sys.answer("osascript", &["-l", "JavaScript", "-"], ok(json));
    }

    fn open_args(sys: &FakeSys) -> Vec<String> {
        sys.calls()
            .into_iter()
            .find(|c| c.program == "osascript" && c.args.first().is_some_and(|a| a == "-"))
            .map(|c| {
                assert_eq!(c.stdin.as_deref(), Some(OPEN.as_bytes()));
                c.args
            })
            .unwrap()
    }

    #[test]
    fn a_tab_with_the_profile_and_values_as_arguments() {
        let t = TempDir::new().unwrap();
        let sys = FakeSys::new(t.path());
        answer_prefs(
            &sys,
            r#"{"default": {"Name": "Default", "Font": "Menlo"}, "peer": false, "screen": [1512, 982]}"#,
        );
        let s = spec(WindowChoice::Config);
        let open: Vec<String> = [
            "-",
            &s.title,
            "worksesh",
            "cd '/w/a b'",
            "cd '/w/a b' && claude --name n",
            "1403",
            "824",
            "1512",
            "982",
            "yo:yo",
            "0",
            "1",
            "",
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        let open_strs: Vec<&str> = open.iter().map(String::as_str).collect();
        sys.answer("osascript", &open_strs, ok("pty-W1/40\n"));
        let l = iterm(Layout::Auto).launch(&sys, &s).unwrap();
        // The script prints the tab it opened, for the record.
        assert_eq!(
            l,
            Launched::Opened {
                opened: format!(
                    "iTerm2 tab '{}' in the 'yo' window (the session in left pane, shell in right)",
                    s.title
                ),
                warnings: vec![],
                tab: Some("pty-W1/40".into()),
            }
        );
        assert_eq!(open_args(&sys), open);
        // The profile was written, and iTerm given time to load it.
        let written = std::fs::read_to_string(
            t.path()
                .join("Library/Application Support/iTerm2/DynamicProfiles/worksesh.json"),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&written).unwrap();
        let p = &v["Profiles"][0];
        assert_eq!(p["Name"], "worksesh");
        assert_eq!(p["Font"], "Menlo");
        assert_eq!(p["Allow Title Setting"], false);
        assert_eq!(p["Custom Tab Title"], "\\(currentSession.user.yoTitle)");
        // And the shell's: named for the session's title, in no workgroup.
        let shell = std::fs::read_to_string(
            t.path()
                .join("Library/Application Support/iTerm2/DynamicProfiles/yo-shell.json"),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&shell).unwrap();
        let p = &v["Profiles"][0];
        assert_eq!(p["Name"], "\\(parentSession.user.yoTitle)");
        assert_eq!(p["Guid"], "yo-shell-dynamic-profile");
        assert_eq!(p["Font"], "Menlo");
        assert_eq!(p["Allow Title Setting"], false);
        assert_eq!(p["Title Components"], 1);
        assert_eq!(p["Triggers"], json!([]));
        assert_eq!(sys.slept().len(), 1);
        // The title is put back, detached, as an argument too.
        let sp = sys.spawned();
        assert_eq!(sp.len(), 1);
        assert_eq!(sp[0].args, ["-", s.title.as_str()]);

        // Unchanged next time: not rewritten, no wait.
        let _ = iterm(Layout::Auto).launch(&sys, &s);
        assert_eq!(sys.slept().len(), 1);
    }

    #[test]
    fn focus_passes_the_tty_and_message_as_arguments() {
        let sys = FakeSys::new("/h");
        let it = iterm(Layout::Auto);
        assert_eq!(
            it.focus(&sys, "/dev/ttys003", None, Some("hi 'there'"))
                .unwrap(),
            Focused::NotFound
        );
        sys.answer("osascript", &["-", "/dev/ttys003", "", ""], ok("found\n"));
        assert_eq!(
            it.focus(&sys, "/dev/ttys003", None, None).unwrap(),
            Focused::Yes
        );
        let c = &sys.calls()[0];
        assert_eq!(c.args, ["-", "/dev/ttys003", "hi 'there'", ""]);
        assert_eq!(c.stdin.as_deref(), Some(FOCUS.as_bytes()));
        // Its terminal not shown, its tab is: a workgroup showing CLI.
        sys.answer(
            "osascript",
            &["-", "/dev/ttys004", "", "pty-W/40"],
            ok("tab\n"),
        );
        assert_eq!(
            it.focus(&sys, "/dev/ttys004", Some("pty-W/40"), None)
                .unwrap(),
            Focused::TabOnly
        );
    }

    #[test]
    fn typing_passes_the_tty_and_keys_as_arguments() {
        let sys = FakeSys::new("/h");
        let it = iterm(Layout::Auto);
        assert_eq!(
            it.type_line(&sys, "/dev/ttys003", "\u{15}", "/quit"),
            Typed::NotFound
        );
        sys.answer(
            "osascript",
            &["-", "/dev/ttys003", "\u{15}", "/quit"],
            ok("typed\n"),
        );
        assert_eq!(
            it.type_line(&sys, "/dev/ttys003", "\u{15}", "/quit"),
            Typed::Yes
        );
        let c = &sys.calls()[0];
        assert_eq!(c.args, ["-", "/dev/ttys003", "\u{15}", "/quit"]);
        assert_eq!(c.stdin.as_deref(), Some(TYPE.as_bytes()));
    }

    #[test]
    fn closing_by_session_then_by_tab() {
        let sys = FakeSys::new("/h");
        let it = iterm(Layout::Auto);
        assert!(it.close_own_tab(&sys, "w0t1p0:UUID", Some("pty-W/40")));
        assert!(it.close_own_tab(&sys, "w0t1p0:UUID", None));
        // Another session's tab: by the tab alone.
        assert!(it.close_tab(&sys, "pty-W/41"));
        let c = sys.calls();
        assert_eq!(c[0].args, ["-", "UUID", "pty-W/40"]);
        assert_eq!(c[1].args, ["-", "UUID", ""]);
        assert_eq!(c[2].args, ["-", "", "pty-W/41"]);
        assert_eq!(c[0].stdin.as_deref(), Some(CLOSE.as_bytes()));
    }

    /// A workgroup tab showing CLI lists only the CLI, untitled: the
    /// session's terminal is shown nowhere, so it's hidden there, and with
    /// no tab recorded yo can't say where it is.
    #[test]
    fn a_session_may_be_hidden_in_a_workgroup_tab() {
        let pane = |tty: &str, tab: &str, title: &str| Pane {
            tty: tty.into(),
            tab: tab.into(),
            title: title.into(),
        };
        let shown = Tabs {
            ttys: vec!["/dev/ttys009".into(), "/dev/ttys011".into()],
            tabs: vec!["pty-W/40".into(), "pty-W/41".into()],
            panes: vec![
                pane("/dev/ttys009", "pty-W/40", "feat"),
                pane("/dev/ttys011", "pty-W/41", ""),
            ],
        };
        let at = |tab, tty| Sought {
            tab,
            tty,
            title: Some("feat"),
        };
        let k = RunnerKind::Iterm;
        assert_eq!(
            k.seen(&shown, &at("pty-W/40", Some("/dev/ttys009"))),
            Seen::InView
        );
        // Its terminal shown nowhere, an untitled peer in its tab.
        assert_eq!(
            k.seen(&shown, &at("pty-W/41", Some("/dev/ttys010"))),
            Seen::Hidden
        );
        // Its terminal shown in another tab: this one isn't its own.
        assert_eq!(
            k.seen(&shown, &at("pty-W/41", Some("/dev/ttys009"))),
            Seen::Unconfirmed
        );
        assert_eq!(k.seen(&shown, &at("pty-W/7", None)), Seen::Closed);

        let s = Some(&shown);
        assert_eq!(k.tab_of(s, None, Some("/dev/ttys009")), Tab::Held);
        assert_eq!(
            k.tab_of(s, Some("pty-W/41"), Some("/dev/ttys010")),
            Tab::Held
        );
        assert_eq!(
            k.tab_of(s, Some("pty-W/7"), Some("/dev/ttys010")),
            Tab::Gone
        );
        // No tab recorded: it may be hidden in one, so yo can't say.
        assert_eq!(k.tab_of(s, None, Some("/dev/ttys010")), Tab::Unknown);
        assert_eq!(k.tab_of(None, Some("pty-W/7"), None), Tab::Unknown);
    }

    #[test]
    fn tabs_from_the_listing_only_while_iterm_runs() {
        let sys = FakeSys::new("/h");
        let it = iterm(Layout::Auto);
        // Not running: nothing has a tab (and iTerm isn't started to ask).
        assert_eq!(it.tabs(&sys), Some(Tabs::default()));
        assert!(!sys.calls().iter().any(|c| c.program == "osascript"));
        sys.answer("pgrep", &["-axq", "iTerm2"], ok(""));
        // Running, but the listing failed: it can't say.
        assert_eq!(it.tabs(&sys), None);
        sys.answer(
            "osascript",
            &["-"],
            ok("/dev/ttys003\tpty-W/27\t[api] a\tb\n/dev/ttys007\t/\t\njunk\n"),
        );
        assert_eq!(
            it.tabs(&sys),
            Some(Tabs {
                ttys: vec!["/dev/ttys003".into(), "/dev/ttys007".into()],
                tabs: vec!["pty-W/27".into()],
                panes: vec![
                    Pane {
                        tty: "/dev/ttys003".into(),
                        tab: "pty-W/27".into(),
                        // A tab in a title is the title's.
                        title: "[api] a\tb".into(),
                    },
                    Pane {
                        tty: "/dev/ttys007".into(),
                        tab: String::new(),
                        title: String::new(),
                    },
                ],
            })
        );
    }

    #[test]
    fn windows_layouts_and_no_profile() {
        let sys = FakeSys::new("/nonexistent-home");
        // A workgroup peer is the shell, so no split; no prefs, no profile.
        answer_prefs(&sys, r#"{"peer": true}"#);
        let r = iterm(Layout::Auto).launch(&sys, &spec(WindowChoice::Window));
        // The open itself failed (no answer), which is an error.
        assert!(matches!(r, Err(Error::Failed(_))));
        let a = open_args(&sys);
        assert_eq!(
            (a[2].as_str(), a[10].as_str(), a[11].as_str()),
            ("", "1", "0")
        );
        assert_eq!((a[7].as_str(), a[8].as_str()), ("0", "0"));

        let sys = FakeSys::new("/nonexistent-home");
        sys.answer("osascript", &[], ok(""));
        let _ = iterm(Layout::Split).launch(&sys, &spec(WindowChoice::Tab));
        let a = open_args(&sys);
        assert_eq!((a[10].as_str(), a[11].as_str()), ("0", "1"));
    }

    /// The profile drops the workgroup triggers it copied (iTerm's Claude
    /// Code ones) and enters yo's workgroup for every harness's program;
    /// other triggers stay.
    #[test]
    fn the_profile_puts_every_harness_in_yo_s_workgroup() {
        let t = TempDir::new().unwrap();
        let sys = FakeSys::new(t.path());
        let theirs = json!([
            {"action": "iTermEnterWorkgroupTrigger", "matchType": 113,
             "eventParams": {"jobName": "claude"}, "parameter": "builtin.claudeCode"},
            {"action": "iTermExitWorkgroupTrigger", "matchType": 114,
             "eventParams": {"jobName": "claude", "leaderOnly": 1}, "parameter": ""},
            {"action": "HighlightTrigger", "regex": "ERROR"},
        ]);
        let prefs = json!({ "default": { "Name": "Default", "Triggers": theirs }, "peer": true });
        answer_prefs(&sys, &prefs.to_string());
        let _ = iterm(Layout::Auto).launch(&sys, &spec(WindowChoice::Tab));
        let written = std::fs::read_to_string(
            t.path()
                .join("Library/Application Support/iTerm2/DynamicProfiles/worksesh.json"),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&written).unwrap();
        let said: Vec<(String, String, String)> = v["Profiles"][0]["Triggers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let s = |v: &Value| v.as_str().unwrap_or("").to_string();
                (
                    s(&t["action"]),
                    s(&t["eventParams"]["jobName"]),
                    s(&t["parameter"]),
                )
            })
            .collect();
        let row = |a: &str, j: &str, p: &str| (a.to_string(), j.to_string(), p.to_string());
        assert_eq!(
            said,
            [
                row("HighlightTrigger", "", ""),
                row("iTermEnterWorkgroupTrigger", "claude", "yo"),
                row("iTermExitWorkgroupTrigger", "claude", ""),
                row("iTermEnterWorkgroupTrigger", "codex", "yo"),
                row("iTermExitWorkgroupTrigger", "codex", ""),
            ]
        );
    }

    /// The layout each setting gives, with yo's workgroup (and its peer)
    /// there and without it: whatever the harness, since every one's tab
    /// enters it.
    #[test]
    fn the_layout_follows_yo_s_workgroup() {
        for (layout, peer, split, warned) in [
            (Layout::Auto, true, false, false),
            (Layout::Auto, false, true, false),
            (Layout::Workgroup, true, false, false),
            (Layout::Workgroup, false, true, true),
            (Layout::Split, true, true, false),
            (Layout::Split, false, true, false),
        ] {
            let sys = FakeSys::new("/nonexistent-home");
            answer_prefs(&sys, &json!({ "peer": peer }).to_string());
            let s = spec(WindowChoice::Tab);
            for split in ["0", "1"] {
                let open = [
                    "-",
                    &s.title,
                    "",
                    "cd '/w/a b'",
                    "cd '/w/a b' && claude --name n",
                    "1403",
                    "824",
                    "0",
                    "0",
                    "yo:yo",
                    "0",
                    split,
                    "",
                ];
                sys.answer("osascript", &open, ok("pty-W1/40\n"));
            }
            let case = format!("{layout:?}, peer {peer}");
            let Ok(Launched::Opened {
                opened, warnings, ..
            }) = iterm(layout).launch(&sys, &s)
            else {
                panic!("{case}")
            };
            assert_eq!(opened.contains("shell in right"), split, "{case}: {opened}");
            assert_eq!(open_args(&sys)[11], u8::from(split).to_string(), "{case}");
            let about = warnings.iter().any(|w| w.contains("no yo workgroup"));
            assert_eq!(about, warned, "{case}: {warnings:?}");
        }
    }

    const KEY: &str = "src__api-worktrees__feat";
    const RUN: &str = "cd '/w/a b' && claude --name n";

    fn resuming() -> LaunchSpec {
        LaunchSpec {
            record: Some(crate::ledger::Key(KEY.into())),
            reuse: true,
            ..spec(WindowChoice::Config)
        }
    }

    /// iTerm running, with these panes marked as the session's.
    fn marked_panes(sys: &FakeSys, lines: &str) {
        sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
        sys.answer_ok("osascript", &["-", KEY], lines);
    }

    /// A login shell (`pid`, under `login`) on `tty`, in the foreground.
    fn login_shell_on(sys: &FakeSys, tty: &str, pid: u32) {
        sys.add_process(pid - 1, "login", Some(tty));
        sys.set_command(pid - 1, "/usr/bin/login -fpl me /x/ShellLauncher");
        sys.add_child(pid, "-zsh", Some(tty), pid - 1);
        sys.set_foreground(tty, pid);
    }

    /// `program` (pid `pid`) run from `shell`, in the foreground.
    fn running_from(sys: &FakeSys, tty: &str, shell: u32, pid: u32, program: &str) {
        sys.add_child(pid, program, Some(tty), shell);
        sys.set_foreground(tty, pid);
    }

    fn ran(sys: &FakeSys, script: &str) -> Vec<Vec<String>> {
        sys.calls()
            .into_iter()
            .filter(|c| c.stdin.as_deref() == Some(script.as_bytes()))
            .map(|c| c.args)
            .collect()
    }

    #[test]
    fn a_resume_reuses_the_idle_pane_it_ran_in() {
        let sys = FakeSys::new("/nonexistent-home");
        // The first marked pane is busy; the second is at its shell.
        marked_panes(&sys, "A\t/dev/ttys001\tpty-W/1\nB\t/dev/ttys002\tpty-W/2\n");
        login_shell_on(&sys, "ttys001", 11);
        running_from(&sys, "ttys001", 11, 12, "vim");
        login_shell_on(&sys, "ttys002", 21);
        let s = resuming();
        sys.answer_ok("osascript", &["-", "B", &s.title, "yo:yo", RUN], "ok\n");
        assert_eq!(
            iterm(Layout::Split).launch(&sys, &s).unwrap(),
            Launched::Reused {
                here: false,
                tab: Some("pty-W/2".into()),
            }
        );
        assert_eq!(ran(&sys, REUSE), [["-", "B", &s.title, "yo:yo", RUN]]);
        assert!(ran(&sys, OPEN).is_empty());
        // The title is kept, as for a new tab.
        assert_eq!(sys.spawned()[0].args, ["-", s.title.as_str()]);
    }

    #[test]
    fn a_pane_that_is_not_free_gets_a_new_tab_instead() {
        type Setup = fn(&FakeSys);
        let cases: [(&str, Setup); 5] = [
            ("something is running", |sys| {
                login_shell_on(sys, "ttys001", 11);
                running_from(sys, "ttys001", 11, 12, "ssh");
            }),
            ("a shell under su", |sys| {
                login_shell_on(sys, "ttys001", 11);
                running_from(sys, "ttys001", 11, 12, "su");
                running_from(sys, "ttys001", 12, 13, "-sh");
            }),
            ("a shell under a shell", |sys| {
                login_shell_on(sys, "ttys001", 11);
                running_from(sys, "ttys001", 11, 12, "zsh");
            }),
            ("yo, run by a script", |sys| {
                login_shell_on(sys, "ttys001", 11);
                running_from(sys, "ttys001", 11, 12, "bash");
                running_from(sys, "ttys001", 12, crate::fake::FAKE_PID, "yo");
            }),
            ("nothing to see", |_| {}),
        ];
        for (case, setup) in cases {
            let sys = FakeSys::new("/nonexistent-home");
            marked_panes(&sys, "A\t/dev/ttys001\tpty-W/1\n");
            setup(&sys);
            let _ = iterm(Layout::Split).launch(&sys, &resuming());
            assert!(ran(&sys, REUSE).is_empty(), "{case}");
            assert_eq!(ran(&sys, OPEN).len(), 1, "{case}");
        }
    }

    #[test]
    fn a_free_pane_that_cannot_be_typed_into_gets_a_new_tab() {
        // The pane closed since it was found, or osascript failed.
        for answer in [Some(ok("notfound\n")), None] {
            let sys = FakeSys::new("/nonexistent-home");
            marked_panes(&sys, "A\t/dev/ttys001\tpty-W/1\n");
            login_shell_on(&sys, "ttys001", 11);
            let s = resuming();
            if let Some(a) = &answer {
                sys.answer("osascript", &["-", "A", &s.title, "yo:yo", RUN], a.clone());
            }
            let _ = iterm(Layout::Split).launch(&sys, &s);
            let open = ran(&sys, OPEN).remove(0);
            let args: Vec<&str> = open.iter().map(String::as_str).collect();
            sys.answer_ok("osascript", &args, "pty-W/2\n");
            let l = iterm(Layout::Split).launch(&sys, &s).unwrap();
            assert!(
                matches!(&l, Launched::Opened { tab: Some(t), .. } if t == "pty-W/2"),
                "{l:?}"
            );
            assert_eq!(ran(&sys, REUSE).len(), 2);
            // Only the new tab's title is kept.
            assert_eq!(sys.spawned().len(), 1);
        }
    }

    #[test]
    fn only_a_resume_looks_and_only_while_iterm_runs() {
        let sys = FakeSys::new("/nonexistent-home");
        marked_panes(&sys, "A\t/dev/ttys001\tpty-W/1\n");
        login_shell_on(&sys, "ttys001", 11);
        let mut s = resuming();
        s.reuse = false;
        let _ = iterm(Layout::Split).launch(&sys, &s);
        assert!(ran(&sys, FIND_PANE).is_empty());
        // A new tab is marked with the session's key, for next time.
        assert_eq!(ran(&sys, OPEN)[0].last().unwrap(), KEY);

        let sys = FakeSys::new("/nonexistent-home");
        let _ = iterm(Layout::Split).launch(&sys, &resuming());
        assert!(ran(&sys, FIND_PANE).is_empty());
        assert_eq!(ran(&sys, OPEN).len(), 1);
    }

    #[test]
    fn from_the_pane_itself_the_command_waits_for_yo_to_exit() {
        let sys = FakeSys::new("/nonexistent-home");
        marked_panes(&sys, "A\t/dev/ttys001\tpty-W/1\n");
        login_shell_on(&sys, "ttys001", 11);
        running_from(&sys, "ttys001", 11, crate::fake::FAKE_PID, "yo");
        let s = resuming();
        assert_eq!(
            iterm(Layout::Split).launch(&sys, &s).unwrap(),
            Launched::Reused {
                here: true,
                tab: Some("pty-W/1".into()),
            }
        );
        assert!(ran(&sys, REUSE).is_empty() && ran(&sys, OPEN).is_empty());
        let sp = sys.spawned();
        assert_eq!(sp[0].program, "/opt/yo/bin/yo");
        let pid = crate::fake::FAKE_PID.to_string();
        assert_eq!(
            sp[0].args,
            [
                "_type-in-pane",
                "--runner=iterm",
                "--",
                &pid,
                "/dev/ttys001",
                "A",
                &s.title,
                "yo:yo",
                RUN
            ]
        );
    }

    #[test]
    fn typing_waits_for_the_shell_to_be_back() {
        let r = Retype {
            pane: "A".into(),
            title: "t".into(),
            marker: "yo:yo".into(),
            line: RUN.into(),
        };
        let args = ["-", "A", "t", "yo:yo", RUN];
        let sys = FakeSys::new("/h");
        sys.answer_ok("osascript", &args, "ok\n");
        login_shell_on(&sys, "ttys001", 11);
        assert!(type_when_free(&sys, 99, "/dev/ttys001", &r));
        assert_eq!(ran(&sys, REUSE), [args]);

        // The yo that asked never exits, or something else took the pane.
        for (pid, busy) in [(12, false), (99, true)] {
            let sys = FakeSys::new("/h");
            login_shell_on(&sys, "ttys001", 11);
            sys.add_child(12, "yo", Some("ttys001"), 11);
            if busy {
                running_from(&sys, "ttys001", 11, 13, "vim");
            }
            assert!(!type_when_free(&sys, pid, "/dev/ttys001", &r));
            assert!(ran(&sys, REUSE).is_empty(), "{pid} {busy}");
        }
    }
}
