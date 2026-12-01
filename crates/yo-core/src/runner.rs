//! Runners: how a session runs (an iTerm tab; later tmux, ACP, another
//! machine).
//!
//! So far: the kind, for ledger records, which also checks the kind's tab
//! ids and finds the pane yo runs in; launching, focusing and closing, by
//! [`iterm::Iterm`] or [`DryLaunch`] (`YO_DRY_LAUNCH`), which says what it
//! would do and does nothing; [`Runners`], one of each kind, so a session
//! is reached through the runner its record names; and the tabs a runner
//! shows, for telling a running session with a tab from one whose tab is
//! gone ([`tab_of`]).
//!
//! A runner needn't have tabs or terminals at all (phase 5's ACP runner has
//! neither): ids, panes and [`Tabs`] are each `None` or empty for one that
//! doesn't.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::harness::Argv;
use crate::ledger::Key;
use crate::sys::{CommandSpec, Sys};

pub mod iterm;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunnerKind {
    /// A record with no runner is iTerm's.
    #[default]
    Iterm,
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
    pub const ALL: &[RunnerKind] = &[RunnerKind::Iterm];
    #[cfg(test)]
    pub const ALL: &[RunnerKind] = &[RunnerKind::Iterm, RunnerKind::Second];

    /// Whether `t` looks like a tab this kind of runner gives. A tab
    /// reaches the runner's commands only as an argument, but a record
    /// edited by hand to hold something else counts as having no tab.
    pub fn valid_tab(self, t: &str) -> bool {
        match self {
            RunnerKind::Iterm => iterm::valid_tab(t),
            #[cfg(test)]
            RunnerKind::Second => t
                .strip_prefix('@')
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
        }
    }

    /// This kind's id for the pane yo runs in, from the environment its
    /// runner gives it (iTerm: `ITERM_SESSION_ID`); `None` outside one.
    /// Use [`crate::Ctx::own_pane`], which knows when the environment is
    /// another session's.
    pub fn own_pane(self, sys: &dyn Sys) -> Option<String> {
        match self {
            RunnerKind::Iterm => iterm::own_pane(sys),
            #[cfg(test)]
            RunnerKind::Second => sys.env_nonempty("YO_TEST_SECOND_PANE"),
        }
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
    /// `iterm` as iTerm's runner and `second` as [`RunnerKind::Second`]'s.
    pub fn pair(iterm: impl Runner + Send + 'a, second: impl Runner + Send + 'a) -> Runners<'a> {
        Runners(vec![
            (RunnerKind::Iterm, Box::new(iterm)),
            (RunnerKind::Second, Box::new(second)),
        ])
    }
}

/// A runner for tests that says what it was asked, opens tabs as `@7`,
/// finds every session, and runs yo in tab `@3`.
#[cfg(test)]
#[derive(Default)]
pub struct Recorder(pub std::sync::Mutex<Vec<String>>);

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
            new_window: false,
            split: false,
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
    /// Brings forward the session on terminal `tty` (`/dev/ttys003`) and
    /// types `message` into it, if given; else the tab `tab` (as
    /// [`Launched::Opened`] gave it), if given, with nothing typed.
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

/// Whether the session running as `pid`, whose tab was recorded as `tab`,
/// still has one, by what the runner shows.
pub fn tab_of(sys: &dyn Sys, tab: Option<&str>, pid: u32, shown: Option<&Tabs>) -> Tab {
    let Some(shown) = shown else {
        return Tab::Unknown;
    };
    let tty = tty_of(sys, pid);
    if tty.is_some_and(|t| shown.ttys.contains(&t))
        || tab.is_some_and(|t| shown.tabs.iter().any(|s| s == t))
    {
        Tab::Held
    } else if tab.is_some() {
        Tab::Gone
    } else {
        Tab::Unknown
    }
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
    /// In a new window or a tab; split with a shell beside it, or not.
    Opened {
        new_window: bool,
        split: bool,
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

/// How many lines the terminal yo is on shows, if it can be asked.
pub fn terminal_rows(sys: &dyn Sys) -> Option<usize> {
    let spec = CommandSpec::new("stty").args(["-f", "/dev/tty", "size"]);
    let out = sys.cmd().run(&spec).ok().filter(|o| o.success())?;
    out.text()
        .split_whitespace()
        .next()?
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakeSys;

    #[test]
    fn a_session_has_a_tab_by_its_terminal_or_its_recorded_tab() {
        let sys = FakeSys::new("/h");
        sys.add_process(30, "claude", Some("ttys009"));
        sys.add_process(31, "claude", Some("ttys010"));
        let shown = Tabs {
            ttys: vec!["/dev/ttys009".into(), "/dev/ttys011".into()],
            tabs: vec!["pty-W/40".into(), "pty-W/41".into()],
            panes: vec![],
        };
        let s = Some(&shown);
        assert_eq!(tab_of(&sys, None, 30, s), Tab::Held);
        // Its terminal isn't shown, but its tab is (a workgroup showing CLI).
        assert_eq!(tab_of(&sys, Some("pty-W/41"), 31, s), Tab::Held);
        assert_eq!(tab_of(&sys, Some("pty-W/7"), 31, s), Tab::Gone);
        // No tab recorded: it may be hidden in one, so yo can't say.
        assert_eq!(tab_of(&sys, None, 31, s), Tab::Unknown);
        assert_eq!(tab_of(&sys, Some("pty-W/7"), 31, None), Tab::Unknown);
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
