//! Runners: where a session runs in a terminal (an iTerm tab, a tmux
//! window; later another machine). A background session runs in its
//! harness's own background mode instead ([`crate::background`]), and is
//! taken over in a runner's tab.
//!
//! So far: the kind, for ledger records, which also checks the kind's tab
//! ids and finds the pane yo runs in; launching, focusing and closing, by
//! [`iterm::Iterm`], [`tmux::Tmux`] or [`DryLaunch`] (`YO_DRY_LAUNCH`), which says what it
//! would do and does nothing; [`Runners`], one of each kind, so a session
//! is reached through the runner its record names; and the tabs a runner
//! shows, and what each kind makes of them, for telling a running session
//! with a tab from one whose tab is gone ([`RunnerKind::tab_of`]) or one
//! hidden in it ([`RunnerKind::seen`]); titles; each runner's settings and
//! its part of `yo setup`.
//!
//! A runner needn't have tabs or terminals at all (one that runs a
//! harness over ACP, later, would have neither): ids, panes and [`Tabs`]
//! are each `None` or empty for one that doesn't.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::harness::Argv;
use crate::ledger::Key;
use crate::sys::{CommandSpec, Sys};

pub mod iterm;
pub mod tmux;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunnerKind {
    /// A record with no runner is iTerm's.
    #[default]
    Iterm,
    Tmux,
    /// A stand-in for a second runner, so tests show sessions reached
    /// through their own record's runner. Tests only.
    #[cfg(test)]
    Second,
}

impl RunnerKind {
    /// Every kind, one runner each in [`Runners`]; an inner runner (one
    /// that runs inside another, as tmux does in iTerm) before an outer
    /// one, for [`crate::Ctx::own_pane`].
    #[cfg(not(test))]
    pub const ALL: &[RunnerKind] = &[RunnerKind::Tmux, RunnerKind::Iterm];
    #[cfg(test)]
    pub const ALL: &[RunnerKind] = &[RunnerKind::Tmux, RunnerKind::Iterm, RunnerKind::Second];

    /// Whether `t` looks like a tab this kind of runner gives. A tab
    /// reaches the runner's commands only as an argument, but a record
    /// edited by hand to hold something else counts as having no tab.
    pub fn valid_tab(self, t: &str) -> bool {
        match self {
            RunnerKind::Iterm => iterm::valid_tab(t),
            RunnerKind::Tmux => tmux::valid_tab(t),
            #[cfg(test)]
            RunnerKind::Second => t
                .strip_prefix('@')
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
        }
    }

    /// This kind's id for the pane yo runs in, from the environment its
    /// runner gives it (iTerm: `ITERM_SESSION_ID`; tmux: `TMUX_PANE`);
    /// `None` outside one.
    /// Use [`crate::Ctx::own_pane`], which knows when the environment is
    /// another session's.
    pub fn own_pane(self, sys: &dyn Sys) -> Option<String> {
        match self {
            RunnerKind::Iterm => iterm::own_pane(sys),
            RunnerKind::Tmux => tmux::own_pane(sys),
            #[cfg(test)]
            RunnerKind::Second => sys.env_nonempty("YO_TEST_SECOND_PANE"),
        }
    }

    /// Its name in the ledger and on the command line (`iterm`).
    pub fn as_str(self) -> &'static str {
        match self {
            RunnerKind::Iterm => "iterm",
            RunnerKind::Tmux => "tmux",
            #[cfg(test)]
            RunnerKind::Second => "second",
        }
    }

    /// The kind named `s`, as [`RunnerKind::as_str`] gives it.
    pub fn parse(s: &str) -> Option<RunnerKind> {
        RunnerKind::ALL.iter().copied().find(|k| k.as_str() == s)
    }

    /// For a resume run from the very pane it reuses (`yo _type-in-pane`,
    /// detached): waits for that yo (`pid`) to exit, then types `r` once
    /// the shell on `tty` is back. Needs no settings, so the helper reads
    /// no config. `false`: nothing was typed.
    pub fn type_when_free(self, sys: &dyn Sys, pid: u32, tty: &str, r: &Retype) -> bool {
        match self {
            RunnerKind::Iterm => iterm::type_when_free(sys, pid, tty, r),
            RunnerKind::Tmux => tmux::type_when_free(sys, pid, tty, r),
            #[cfg(test)]
            RunnerKind::Second => false,
        }
    }

    /// Its name, for messages (`iTerm2`).
    pub fn name(self) -> &'static str {
        match self {
            RunnerKind::Iterm => iterm::NAME,
            RunnerKind::Tmux => tmux::NAME,
            #[cfg(test)]
            RunnerKind::Second => "second",
        }
    }

    /// What a [`Seen::Hidden`] session's tab shows instead, for messages
    /// (iTerm: its workgroup's CLI view).
    pub fn hidden_view(self) -> &'static str {
        match self {
            RunnerKind::Iterm => iterm::HIDDEN_VIEW,
            RunnerKind::Tmux => tmux::HIDDEN_VIEW,
            #[cfg(test)]
            RunnerKind::Second => "its other view",
        }
    }

    /// How a session comes to run on with its tab closed, for `yo
    /// sessions`' legend. `None`: closing its tab ends it.
    pub fn tabless_why(self) -> Option<&'static str> {
        match self {
            RunnerKind::Iterm => Some(iterm::TABLESS_WHY),
            RunnerKind::Tmux => None,
            #[cfg(test)]
            RunnerKind::Second => None,
        }
    }

    /// How long a session whose tab was just closed may still run (iTerm
    /// keeps it for its undo window), before it's left running for good.
    pub fn undo_window(self) -> Duration {
        match self {
            RunnerKind::Iterm => iterm::UNDO_WINDOW,
            RunnerKind::Tmux => Duration::ZERO,
            #[cfg(test)]
            RunnerKind::Second => Duration::ZERO,
        }
    }

    /// Whether the session on terminal `tty`, whose tab was recorded as
    /// `tab`, still has one, by what this kind's runner shows (`tabs`:
    /// `None` when it can't say).
    pub fn tab_of(self, tabs: Option<&Tabs>, tab: Option<&str>, tty: Option<&str>) -> Tab {
        match self {
            RunnerKind::Iterm => iterm::tab_of(tabs, tab, tty),
            RunnerKind::Tmux => tmux::tab_of(tabs, tab, tty),
            #[cfg(test)]
            RunnerKind::Second => tab_of_plain(tabs, tab, tty).unwrap_or(Tab::Gone),
        }
    }

    /// What this kind's runner shows (`tabs`) of `s` in its recorded tab.
    pub fn seen(self, tabs: &Tabs, s: &Sought<'_>) -> Seen {
        match self {
            RunnerKind::Iterm => iterm::seen(tabs, s),
            RunnerKind::Tmux => tmux::seen(tabs, s),
            #[cfg(test)]
            RunnerKind::Second => seen_plain(tabs, s),
        }
    }
}

/// Every kind's name, for a message about none in particular: "tmux or
/// iTerm2".
pub fn names() -> String {
    let all: Vec<&str> = RunnerKind::ALL.iter().map(|k| k.name()).collect();
    all.join(" or ")
}

/// A session looked for in the tab recorded for it ([`RunnerKind::seen`]).
#[derive(Clone, Copy, Debug)]
pub struct Sought<'a> {
    pub tab: &'a str,
    /// Its terminal (`/dev/ttys003`), if it's running and has one.
    pub tty: Option<&'a str>,
    /// The title yo gave it, if any.
    pub title: Option<&'a str>,
}

/// What a runner shows of a session in the tab recorded for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Its terminal is in view there: typing reaches it.
    InView,
    /// The tab is its own, but shows something else (iTerm: a workgroup
    /// showing its CLI), so it can be brought forward but not typed into.
    Hidden,
    /// The tab is open, but nothing in it shows it's still its own (after a
    /// restart, an old tab id can be another tab's).
    Unconfirmed,
    /// The tab isn't open.
    Closed,
}

/// [`RunnerKind::seen`] for a runner whose tabs show everything in them:
/// in view by its terminal, its own by its title.
pub(crate) fn seen_plain(tabs: &Tabs, s: &Sought<'_>) -> Seen {
    if !tabs.tabs.iter().any(|t| t == s.tab) {
        return Seen::Closed;
    }
    let here = || tabs.panes.iter().filter(|p| p.tab == s.tab);
    if here().any(|p| s.tty == Some(p.tty.as_str())) {
        Seen::InView
    } else if here().any(|p| s.title.is_some_and(|t| !t.is_empty() && t == p.title)) {
        Seen::Hidden
    } else {
        Seen::Unconfirmed
    }
}

/// [`RunnerKind::tab_of`], as far as any runner can tell: `None` when
/// neither its terminal is shown nor a tab recorded, which each runner
/// answers for itself.
pub(crate) fn tab_of_plain(
    tabs: Option<&Tabs>,
    tab: Option<&str>,
    tty: Option<&str>,
) -> Option<Tab> {
    let Some(shown) = tabs else {
        return Some(Tab::Unknown);
    };
    if tty.is_some_and(|t| shown.ttys.iter().any(|s| s == t))
        || tab.is_some_and(|t| shown.tabs.iter().any(|s| s == t))
    {
        Some(Tab::Held)
    } else if tab.is_some() {
        Some(Tab::Gone)
    } else {
        None
    }
}

/// Where a session is: the runner its record names, and the tab that
/// runner last gave it, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Where<'a> {
    pub runner: RunnerKind,
    pub tab: Option<&'a str>,
}

impl<'a> Where<'a> {
    pub fn of(rec: &'a crate::ledger::Record) -> Where<'a> {
        Where {
            runner: rec.runner(),
            tab: rec.tab(),
        }
    }
}

/// The pane yo runs in, and the kind of runner that shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnPane {
    pub runner: RunnerKind,
    /// The runner's id for it (iTerm: `ITERM_SESSION_ID`).
    pub id: String,
}

/// One runner of each kind: a session is reached through the one its
/// record names, and a new one launched by the one its plan names.
pub struct Runners<'a>(Vec<(RunnerKind, Box<dyn Runner + Send + 'a>)>);

impl<'a> Runners<'a> {
    /// The runners `make` gives, one for each kind.
    pub fn new(make: impl Fn(RunnerKind) -> Box<dyn Runner + Send + 'a>) -> Runners<'a> {
        Runners(RunnerKind::ALL.iter().map(|&k| (k, make(k))).collect())
    }

    /// The real ones, set up as the defaults say.
    pub fn real(d: &crate::registry::Defaults) -> Runners<'a> {
        Runners::new(|kind| match kind {
            RunnerKind::Iterm => Box::new(iterm::Iterm::new(d)),
            RunnerKind::Tmux => Box::new(tmux::Tmux::new(d)),
            #[cfg(test)]
            RunnerKind::Second => Box::new(DryLaunch { kind }),
        })
    }

    /// `YO_DRY_LAUNCH`'s: each kind's a [`DryLaunch`].
    pub fn dry() -> Runners<'a> {
        Runners::new(|kind| Box::new(DryLaunch { kind }))
    }

    /// `runner` for its own kind, and a [`DryLaunch`] for each other.
    #[cfg(test)]
    pub fn only(runner: impl Runner + Send + 'a) -> Runners<'a> {
        let mut all = Runners::dry();
        if let Some(slot) = all.0.iter_mut().find(|(k, _)| *k == runner.kind()) {
            slot.1 = Box::new(runner);
        }
        all
    }

    /// The runner of `kind`.
    pub fn get(&self, kind: RunnerKind) -> &dyn Runner {
        match self.0.iter().find(|(k, _)| *k == kind) {
            Some((_, r)) => &**r,
            None => unreachable!("Runners::new makes a runner of every kind"),
        }
    }

    /// What each runner shows, for [`tab_of`].
    pub fn shown(&self, sys: &dyn Sys) -> Shown {
        Shown(self.0.iter().map(|(k, r)| (*k, r.tabs(sys))).collect())
    }

    /// Whether they really end sessions: either all do, or (dry, from
    /// [`Runners::dry`]) none does and each says it would.
    pub fn ends_sessions(&self) -> bool {
        self.0.iter().any(|(_, r)| r.ends_sessions())
    }
}

#[cfg(test)]
impl<'a> Runners<'a> {
    /// `iterm` as iTerm's runner and `second` as [`RunnerKind::Second`]'s
    /// (tmux's a dry one).
    pub fn pair(iterm: impl Runner + Send + 'a, second: impl Runner + Send + 'a) -> Runners<'a> {
        Runners(vec![
            (
                RunnerKind::Tmux,
                Box::new(DryLaunch {
                    kind: RunnerKind::Tmux,
                }),
            ),
            (RunnerKind::Iterm, Box::new(iterm)),
            (RunnerKind::Second, Box::new(second)),
        ])
    }
}

/// A runner for tests that says what it was asked, opens tabs as `@7`,
/// finds every session, runs yo in tab `@3`, and shows the tabs it's
/// given (none: it can't say).
#[cfg(test)]
#[derive(Default)]
pub struct Recorder(pub std::sync::Mutex<Vec<String>>, pub Option<Tabs>);

#[cfg(test)]
impl Recorder {
    fn said(&self, what: String) {
        self.0.lock().unwrap().push(what);
    }

    pub fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl Runner for Recorder {
    fn kind(&self) -> RunnerKind {
        RunnerKind::Second
    }
    fn launch(&self, _: &dyn Sys, spec: &LaunchSpec) -> Result<Launched> {
        self.said(format!("launch {}", spec.title));
        Ok(Launched::Opened {
            opened: format!("tab '{}'", spec.title),
            warnings: vec![],
            tab: Some("@7".into()),
        })
    }
    fn focus(
        &self,
        _: &dyn Sys,
        _: &str,
        tab: Option<&str>,
        message: Option<&str>,
    ) -> Result<Focused> {
        self.said(format!("focus {tab:?} {message:?}"));
        Ok(Focused::Yes)
    }
    fn close_own_tab(&self, _: &dyn Sys, session: &str, tab: Option<&str>) -> bool {
        self.said(format!("close own {session} {tab:?}"));
        true
    }
    fn close_tab(&self, _: &dyn Sys, tab: &str) -> bool {
        self.said(format!("close {tab}"));
        true
    }
    fn type_line(&self, _: &dyn Sys, tty: &str, _: &str, line: &str) -> Typed {
        self.said(format!("type {tty} {line}"));
        Typed::Yes
    }
    fn own_tab(&self, _: &dyn Sys, _: &str) -> Option<String> {
        Some("@3".into())
    }
    fn tabs(&self, _: &dyn Sys) -> Option<Tabs> {
        self.1.clone()
    }
}

/// A runner for tests that fails the test if it's used at all: the runner a
/// session's record doesn't name.
#[cfg(test)]
pub struct Untouched;

#[cfg(test)]
impl Runner for Untouched {
    fn kind(&self) -> RunnerKind {
        RunnerKind::Iterm
    }
    fn launch(&self, _: &dyn Sys, _: &LaunchSpec) -> Result<Launched> {
        panic!("launched through the wrong runner")
    }
    fn focus(&self, _: &dyn Sys, _: &str, _: Option<&str>, _: Option<&str>) -> Result<Focused> {
        panic!("focused through the wrong runner")
    }
    fn close_own_tab(&self, _: &dyn Sys, _: &str, _: Option<&str>) -> bool {
        panic!("closed through the wrong runner")
    }
    fn close_tab(&self, _: &dyn Sys, _: &str) -> bool {
        panic!("closed through the wrong runner")
    }
    fn tabs(&self, _: &dyn Sys) -> Option<Tabs> {
        panic!("asked the wrong runner for its tabs")
    }
    fn own_tab(&self, _: &dyn Sys, _: &str) -> Option<String> {
        panic!("asked the wrong runner for its own tab")
    }
    fn type_line(&self, _: &dyn Sys, _: &str, _: &str, _: &str) -> Typed {
        panic!("typed through the wrong runner")
    }
}

/// A runner lent, as tests lend theirs to [`Runners`] and look at it after.
impl<R: Runner + Sync + ?Sized> Runner for &R {
    fn kind(&self) -> RunnerKind {
        (**self).kind()
    }
    fn launch(&self, sys: &dyn Sys, spec: &LaunchSpec) -> Result<Launched> {
        (**self).launch(sys, spec)
    }
    fn focus(
        &self,
        sys: &dyn Sys,
        tty: &str,
        tab: Option<&str>,
        message: Option<&str>,
    ) -> Result<Focused> {
        (**self).focus(sys, tty, tab, message)
    }
    fn close_own_tab(&self, sys: &dyn Sys, session: &str, tab: Option<&str>) -> bool {
        (**self).close_own_tab(sys, session, tab)
    }
    fn close_tab(&self, sys: &dyn Sys, tab: &str) -> bool {
        (**self).close_tab(sys, tab)
    }
    fn tabs(&self, sys: &dyn Sys) -> Option<Tabs> {
        (**self).tabs(sys)
    }
    fn own_tab(&self, sys: &dyn Sys, session: &str) -> Option<String> {
        (**self).own_tab(sys, session)
    }
    fn type_line(&self, sys: &dyn Sys, tty: &str, clear: &str, line: &str) -> Typed {
        (**self).type_line(sys, tty, clear, line)
    }
    fn ends_sessions(&self) -> bool {
        (**self).ends_sessions()
    }
    fn retitle_own(&self, sys: &dyn Sys, pane: &str, title: &str) -> Result<bool> {
        (**self).retitle_own(sys, pane, title)
    }
    fn hold_title(&self, sys: &dyn Sys, title: &str) {
        (**self).hold_title(sys, title);
    }
    fn own_title(&self, sys: &dyn Sys, pane: &str) -> Option<String> {
        (**self).own_title(sys, pane)
    }
    fn mark_own(&self, sys: &dyn Sys, pane: &str, key: &str) {
        (**self).mark_own(sys, pane, key);
    }
    fn resync_titles(&self, sys: &dyn Sys) {
        (**self).resync_titles(sys);
    }
}

/// What each runner shows ([`Runner::tabs`]), by kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown(pub Vec<(RunnerKind, Option<Tabs>)>);

impl Shown {
    /// What the runner of `kind` shows; `None`: it can't say, or wasn't
    /// asked.
    pub fn of(&self, kind: RunnerKind) -> Option<&Tabs> {
        self.0
            .iter()
            .find(|(k, _)| *k == kind)
            .and_then(|(_, t)| t.as_ref())
    }

    /// Only iTerm's.
    #[cfg(test)]
    pub fn iterm(tabs: Tabs) -> Shown {
        Shown(vec![(RunnerKind::Iterm, Some(tabs))])
    }
}

pub trait Runner {
    fn kind(&self) -> RunnerKind;
    fn launch(&self, sys: &dyn Sys, spec: &LaunchSpec) -> Result<Launched>;
    /// Types `message`, if given, into the session on terminal `tty`
    /// (`/dev/ttys003`), then brings it forward; else brings forward the
    /// tab `tab` (as [`Launched::Opened`] gave it), if given, with nothing
    /// typed.
    /// `Focused::NotFound` when it finds neither.
    fn focus(
        &self,
        sys: &dyn Sys,
        tty: &str,
        tab: Option<&str>,
        message: Option<&str>,
    ) -> Result<Focused>;
    /// Closes the tab holding `session`, the one yo runs in (which may end
    /// yo too), or else the tab `tab`. `false`: nothing was closed (a dry
    /// run).
    fn close_own_tab(&self, sys: &dyn Sys, session: &str, tab: Option<&str>) -> bool;
    /// Closes tab `tab` (as [`Launched::Opened`] gave it), another
    /// session's, every member of it. `false`: nothing was closed (a dry
    /// run).
    fn close_tab(&self, sys: &dyn Sys, tab: &str) -> bool;
    /// The terminals and tabs it shows, for [`tab_of`]. `None`: it can't
    /// say.
    fn tabs(&self, _sys: &dyn Sys) -> Option<Tabs> {
        None
    }
    /// The tab holding `session`, the one yo runs in, as [`Launched::Opened`]
    /// gives tabs. `None`: it can't say.
    fn own_tab(&self, _sys: &dyn Sys, _session: &str) -> Option<String> {
        None
    }
    /// Types `clear` (if not empty), then `line`, then Enter, into the
    /// session on terminal `tty` (`/dev/ttys003`), without bringing it
    /// forward. `Typed::NotFound` (the default) when nothing shown is on
    /// that terminal.
    fn type_line(&self, _sys: &dyn Sys, _tty: &str, _clear: &str, _line: &str) -> Typed {
        Typed::NotFound
    }
    /// Whether it really ends sessions (a dry runner says it would).
    fn ends_sessions(&self) -> bool {
        true
    }

    // Titles, for `yo title` and `yo adopt`: these work on the pane yo runs
    // in, `pane` as [`RunnerKind::own_pane`] gives it. A runner with no
    // titles keeps the defaults, which do nothing.

    /// Retitles every pane of the tab holding `pane`. `Ok(false)`: no such
    /// tab.
    fn retitle_own(&self, _sys: &dyn Sys, _pane: &str, _title: &str) -> Result<bool> {
        Ok(false)
    }
    /// Keeps `title` as the session's name for a while, detached, when
    /// something else (a harness, a workgroup) would rename it.
    fn hold_title(&self, _sys: &dyn Sys, _title: &str) {}
    /// The title yo gave `pane`'s tab, if any.
    fn own_title(&self, _sys: &dyn Sys, _pane: &str) -> Option<String> {
        None
    }
    /// Marks `pane` as running the session with ledger key `key`, so a
    /// resume can reuse it.
    fn mark_own(&self, _sys: &dyn Sys, _pane: &str, _key: &str) {}
    /// Every session yo titled gets its title back.
    fn resync_titles(&self, _sys: &dyn Sys) {}
}

/// A command for a pane that has run a session before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retype {
    /// The runner's id for the pane.
    pub pane: String,
    pub title: String,
    /// The window group's marker (`yo:<group>`).
    pub marker: String,
    /// The `cd` and the command, as one line.
    pub line: String,
}

/// What [`Runner::type_line`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Yes,
    NotFound,
    /// Nothing ran.
    Dry,
}

/// What a runner shows: the terminals of its sessions, and their tabs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    /// `/dev/ttys003`.
    pub ttys: Vec<String>,
    pub tabs: Vec<String>,
    /// Each session shown, with its terminal, tab and title together.
    pub panes: Vec<Pane>,
}

/// A session a runner shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pane {
    /// `/dev/ttys003`.
    pub tty: String,
    /// Empty when it has none yo could use.
    pub tab: String,
    /// The title yo gave it (iTerm: `user.yoTitle`); empty if none.
    pub title: String,
}

/// Whether a running session still has a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Held,
    /// The runner shows neither its terminal nor its tab: closing the tab
    /// left it running.
    Gone,
    /// The runner can't say, or the session's tab was never recorded and
    /// its terminal isn't shown (it may be a hidden member of its tab).
    Unknown,
}

/// The runner whose tabs show live session `l`'s terminal, if one does:
/// where a session with no record runs.
pub fn showing(
    sys: &dyn Sys,
    shown: &Shown,
    l: &crate::harness::LiveSession,
) -> Option<RunnerKind> {
    let tty = tty_of(sys, l.pid)?;
    RunnerKind::ALL
        .iter()
        .copied()
        .find(|&k| shown.of(k).is_some_and(|t| t.ttys.contains(&tty)))
}

/// The terminal process `pid` runs on, as runners show them
/// (`/dev/ttys003`).
pub fn tty_of(sys: &dyn Sys, pid: u32) -> Option<String> {
    sys.procs().tty(pid).map(|t| {
        if t.starts_with("/dev/") {
            t
        } else {
            format!("/dev/{t}")
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Focused {
    Yes,
    /// Its tab, but not the session itself: its tab shows something else
    /// (a workgroup's CLI), so nothing was typed.
    TabOnly,
    NotFound,
    /// Brought forward where it runs, but nothing shows it (tmux: no client
    /// is attached): `attach` is the line that would.
    NoClient {
        attach: String,
    },
    /// Nothing ran: what would have.
    Dry {
        tty: String,
    },
}

/// A session to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub dir: PathBuf,
    pub title: String,
    pub argv: Argv,
    pub window: WindowChoice,
    /// The runner that opens it: the one its record names.
    pub runner: RunnerKind,
    /// The shared window it joins, unless it gets a window of its own.
    pub group: String,
    /// The ledger record that gets the new tab, once it's open.
    pub record: Option<Key>,
    /// Reopen it in the pane it ran in before (by `record`), if that's
    /// still open and free: a resume not told where to go.
    pub reuse: bool,
}

/// Where a session's tab goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowChoice {
    /// A tab in the shared window (`--tab`).
    Tab,
    /// A window of its own (`--new-window`).
    Window,
    /// What `YO_WINDOW_MODE` says.
    #[default]
    Config,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launched {
    /// Nothing ran: the line that would have.
    Dry { line: String },
    /// In a new window or a tab.
    Opened {
        /// What it opened, as yo says it (`iTerm2 tab 'feat' in the 'yo'
        /// window (...)`).
        opened: String,
        warnings: Vec<String>,
        /// The tab it opened in, if the runner could say.
        tab: Option<String>,
    },
    /// In the tab it ran in before.
    Reused {
        /// The pane yo runs in: the command is typed once yo exits.
        here: bool,
        tab: Option<String>,
    },
}

/// `YO_DRY_LAUNCH`: says what it would launch, and launches nothing, in
/// place of the runner of `kind`.
#[derive(Debug, Default)]
pub struct DryLaunch {
    pub kind: RunnerKind,
}

impl Runner for DryLaunch {
    fn kind(&self) -> RunnerKind {
        self.kind
    }

    fn launch(&self, _sys: &dyn Sys, spec: &LaunchSpec) -> Result<Launched> {
        Ok(Launched::Dry {
            line: spec.argv.line(),
        })
    }

    fn focus(
        &self,
        _sys: &dyn Sys,
        tty: &str,
        _tab: Option<&str>,
        _message: Option<&str>,
    ) -> Result<Focused> {
        Ok(Focused::Dry {
            tty: tty.to_string(),
        })
    }

    fn close_own_tab(&self, _sys: &dyn Sys, _session: &str, _tab: Option<&str>) -> bool {
        false
    }

    fn close_tab(&self, _sys: &dyn Sys, _tab: &str) -> bool {
        false
    }

    fn type_line(&self, _sys: &dyn Sys, _tty: &str, _clear: &str, _line: &str) -> Typed {
        Typed::Dry
    }

    fn ends_sessions(&self) -> bool {
        false
    }
}

/// Each runner's settings, read with the rest of the registry's defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub iterm: iterm::Settings,
    pub tmux: tmux::Settings,
}

impl Settings {
    /// From the config's `defaults`, `get` giving each one's environment
    /// variable if set, else the file's value.
    pub fn read(
        d: &crate::config::DefaultsCfg,
        get: &dyn Fn(&str, &Option<crate::config::Text>) -> Option<String>,
    ) -> Result<Settings> {
        Ok(Settings {
            iterm: iterm::Settings::read(d, get)?,
            tmux: tmux::Settings::read(d, get)?,
        })
    }
}

/// A runner's part of `yo setup`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupStep {
    Iterm(iterm::SetupStep),
}

/// A [`SetupStep`] as setup lists it: `verb`, then `what`; then the file
/// what was there is saved to, if any, saying what it holds; then a note
/// for after, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupSaid {
    pub verb: &'static str,
    pub what: String,
    pub saved: Option<(&'static str, PathBuf)>,
    pub after: Option<&'static str>,
}

impl SetupStep {
    pub fn said(&self) -> SetupSaid {
        match self {
            SetupStep::Iterm(s) => s.said(),
        }
    }

    pub fn apply(&self, sys: &dyn Sys) -> Result<()> {
        match self {
            SetupStep::Iterm(s) => s.apply(sys),
        }
    }
}

/// What `yo setup` does for each runner (with `uninstall`: takes out what
/// it put in), saving what it replaces in `backups`, named for `stamp`.
/// iTerm2's steps only on macOS, where it runs.
pub fn setup(
    sys: &dyn Sys,
    uninstall: bool,
    backups: &std::path::Path,
    stamp: &str,
    notes: &mut Vec<crate::plan::Note>,
) -> Vec<SetupStep> {
    let mut steps = Vec::new();
    for kind in RunnerKind::ALL {
        match kind {
            RunnerKind::Iterm if sys.os() != "macos" => {}
            RunnerKind::Iterm => steps.extend(
                iterm::setup(sys, uninstall, backups, stamp, notes)
                    .into_iter()
                    .map(SetupStep::Iterm),
            ),
            RunnerKind::Tmux => {}
            #[cfg(test)]
            RunnerKind::Second => {}
        }
    }
    steps
}

/// How often, and how long, [`when_free`] waits for the yo that asked for
/// it to exit (`resume-all` may sit at a question).
const OWN_POLL: Duration = Duration::from_millis(200);
const OWN_WAIT: Duration = Duration::from_secs(600);
/// How long its shell then gets to be back at its prompt.
const PROMPT_WAIT: Duration = Duration::from_secs(5);

/// For [`RunnerKind::type_when_free`]: waits for the yo `pid` to exit,
/// then for its pane to be `idle` (its shell back at its prompt). Typed
/// while yo ran, a line would sit in the terminal's input, which cuts long
/// lines off and which yo's own questions read. `false`: it didn't come
/// free in time.
pub(crate) fn when_free(sys: &dyn Sys, pid: u32, idle: &dyn Fn() -> bool) -> bool {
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
        if idle() {
            return true;
        }
        if waited >= PROMPT_WAIT {
            return false;
        }
    }
}

/// How many lines the terminal yo is on shows, if it can be asked. `stty`
/// reads its input's terminal, which BSD's and GNU's `stty` agree on
/// (they name a terminal with `-f` and `-F`, respectively).
pub fn terminal_rows(sys: &dyn Sys) -> Option<usize> {
    let spec = CommandSpec::new("sh").args(["-c", "stty size </dev/tty"]);
    let out = sys.cmd().run(&spec).ok().filter(|o| o.success())?;
    out.text()
        .split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// The variables a server yo starts keeps (a tmux server, Codex's app-server),
/// as a login would have them, so it doesn't hand the identity of the session
/// or tab it was started from (`CLAUDE_CODE_*`, `CODEX_THREAD_ID`,
/// `YO_SESSION_KEY`, `ITERM_SESSION_ID`) to everything it runs; and every `LC_*`, `XDG_*` and `YO_*` but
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

/// `line` as it's typed into a shell that may be starting, or have keys a
/// person pressed in its input (#230): ctrl-u first, so those don't end up
/// in the command (`hcd ...`). Written together with its Enter, so no key
/// lands between them either. Twice, since the first is spent if a key left
/// the line editor waiting for another (ctrl-v). Never ctrl-c: that would
/// end a shell's startup files.
///
/// Typed rather than given to the terminal as the tab's command: run that
/// way, a session stopped with ctrl-z is lost (the shell left behind has no
/// job to `fg`), and in zsh an interrupt closes the tab.
pub(crate) fn shell_input(line: &str) -> String {
    format!("\u{15}\u{15}{line}")
}

/// The environment a server yo starts gets ([`KEEP`]), sorted by name.
pub fn login_env(sys: &dyn Sys) -> Vec<(String, String)> {
    let mut names = sys.env_names();
    names.sort();
    let harnesses = crate::harness::config_vars();
    names
        .into_iter()
        .filter(|k| {
            KEEP.contains(&k.as_str())
                || harnesses.contains(k)
                || k.starts_with("LC_")
                || k.starts_with("XDG_")
                || (k.starts_with("YO_") && k != "YO_SESSION_KEY")
        })
        .filter_map(|k| sys.env(&k).map(|v| (k, v)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeSys;

    #[test]
    fn a_plain_runner_shows_a_session_by_its_terminal_or_its_title() {
        let shown = Tabs {
            ttys: vec!["/dev/ttys009".into()],
            tabs: vec!["@1".into(), "@2".into()],
            panes: vec![
                Pane {
                    tty: "/dev/ttys009".into(),
                    tab: "@1".into(),
                    title: "a".into(),
                },
                Pane {
                    tty: String::new(),
                    tab: "@2".into(),
                    title: String::new(),
                },
            ],
        };
        let at = |tab, tty, title| Sought { tab, tty, title };
        let k = RunnerKind::Second;
        assert_eq!(
            k.seen(&shown, &at("@1", Some("/dev/ttys009"), None)),
            Seen::InView
        );
        assert_eq!(k.seen(&shown, &at("@1", None, Some("a"))), Seen::Hidden);
        assert_eq!(
            k.seen(&shown, &at("@1", None, Some("b"))),
            Seen::Unconfirmed
        );
        // An untitled pane, with its terminal shown nowhere: no workgroup
        // to hide it, so nothing says it's its own.
        assert_eq!(
            k.seen(&shown, &at("@2", Some("/dev/ttys010"), None)),
            Seen::Unconfirmed
        );
        assert_eq!(k.seen(&shown, &at("@7", None, None)), Seen::Closed);
        // With no tab recorded and its terminal not shown, it's gone.
        assert_eq!(
            k.tab_of(Some(&shown), None, Some("/dev/ttys010")),
            Tab::Gone
        );
        assert_eq!(k.tab_of(Some(&shown), Some("@2"), None), Tab::Held);
        assert_eq!(k.tab_of(None, Some("@2"), None), Tab::Unknown);
    }

    #[test]
    fn tabs_are_checked_by_their_runner() {
        let iterm = "pty-D1673866-7462-4209-819C-1416E93F1CD2/31";
        assert!(RunnerKind::Iterm.valid_tab(iterm));
        assert!(!RunnerKind::Second.valid_tab(iterm));
        assert!(RunnerKind::Second.valid_tab("@3"));
        assert!(!RunnerKind::Iterm.valid_tab("@3"));
        for bad in ["", "w", "/3", "w/", "w/x", "w x/3", "w/3\n", "a'b/1"] {
            assert!(!RunnerKind::Iterm.valid_tab(bad), "{bad}");
        }
    }

    #[test]
    fn each_kind_finds_its_own_pane() {
        let sys = FakeSys::new("/h");
        sys.set_env("ITERM_SESSION_ID", "w0t1p0:ABC");
        assert_eq!(
            RunnerKind::Iterm.own_pane(&sys).as_deref(),
            Some("w0t1p0:ABC")
        );
        assert_eq!(RunnerKind::Second.own_pane(&sys), None);
    }

    #[test]
    fn a_dry_runner_stands_in_for_each_kind() {
        let r = Runners::dry();
        for &k in RunnerKind::ALL {
            assert_eq!(r.get(k).kind(), k);
        }
        assert!(!r.ends_sessions());
    }
}
