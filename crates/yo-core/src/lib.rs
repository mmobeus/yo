//! yo's logic: config, the ledger, sessions, harnesses and runners. Synchronous.
//!
//! The core never prints: output is the caller's job.
//! Every outside effect (commands, the clock, randomness, the environment)
//! goes through [`sys`]; `clippy.toml` in this crate bans the direct calls
//! everywhere else. See `docs/design/core.md`.

#![deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)]

use std::fs;
use std::path::Path;
use std::sync::Arc;

pub mod agent;
pub mod app;
pub mod approvals;
pub mod background;
pub mod config;
pub mod create;
pub mod down;
pub mod end;
pub mod error;
pub mod events;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod git;
pub mod github;
pub mod harness;
pub mod history;
pub mod ledger;
pub mod machine;
pub mod messages;
pub mod naming;
pub mod ojson;
pub mod paths;
pub mod place;
pub mod plan;
pub mod reach;
#[cfg(test)]
mod realgit;
pub mod registry;
pub mod resolve;
pub mod runner;
pub mod session;
pub mod setup;
mod sock;
pub mod status;
pub mod submodules;
pub mod sweep;
pub mod sys;
pub mod ws;

pub use error::{Error, Result};

use harness::{Harness, LiveSession};
use ledger::{Ledger, SyncClone};
use paths::Paths;
use registry::Registry;
use sys::Sys;

/// What every command runs with.
pub struct Ctx {
    pub sys: Arc<dyn Sys>,
    pub paths: Paths,
    pub registry: Registry,
    pub harnesses: Vec<Box<dyn Harness>>,
}

impl Ctx {
    /// Loads softly: no config is single-repo mode against `cwd`, and no
    /// repos at all is fine (commands that need one say so themselves).
    pub fn load(sys: Arc<dyn Sys>, cwd: &Path) -> Result<Ctx> {
        let paths = Paths::new(&*sys);
        let registry = Registry::load(&*sys, &paths.config, cwd)?;
        Ok(Ctx {
            sys,
            paths,
            registry,
            harnesses: harness::all(),
        })
    }

    pub fn ledger(&self) -> Ledger {
        Ledger::new(self.sys.clone(), self.paths.clone())
    }

    /// Every harness's live sessions.
    pub fn live(&self) -> Vec<LiveSession> {
        self.harnesses
            .iter()
            .flat_map(|h| h.live(&*self.sys))
            .collect()
    }

    /// The harness named `name`.
    pub fn harness(&self, name: &str) -> Result<&dyn Harness> {
        harness::find(&self.harnesses, name)
    }

    /// The harness a ledger record's session runs on.
    pub fn harness_of(&self, rec: &ledger::Record) -> Result<&dyn Harness> {
        self.harness(rec.harness.as_deref().unwrap_or(harness::DEFAULT))
    }

    /// Gives each record of a harness that reports its own ids, and has
    /// none yet, the id the harness has reported since: oldest records
    /// first, each id to one record. A background session's record gets
    /// the id of the live session with its background id. Best effort: a ledger that can't be
    /// written stays as it was.
    pub fn learn_ids(&self) {
        let ledger = self.ledger();
        let all = ledger.all();
        let mut taken: Vec<String> = all
            .iter()
            .filter_map(|e| e.record.id().map(str::to_string))
            .collect();
        let mut waiting: Vec<ledger::Entry> = all
            .into_iter()
            .filter(|e| e.record.id().is_none())
            .collect();
        waiting.sort_by_key(|e| e.record.created_at);
        let mut live: Option<Vec<LiveSession>> = None;
        for mut e in waiting {
            let Ok(h) = self.harness_of(&e.record) else {
                continue;
            };
            // A background session's id is its live session's, found by
            // its background id.
            if let Some(bg) = e.record.background() {
                let live = live.get_or_insert_with(|| self.live());
                if let Some(l) = live.iter().find(|l| {
                    l.harness == h.name()
                        && l.background.as_deref() == Some(bg)
                        && !taken.contains(&l.id)
                }) {
                    e.record.session_id = Some(l.id.clone());
                    if ledger.write(&mut e).is_ok() {
                        taken.push(l.id.clone());
                    }
                }
                continue;
            }
            let (Some(since), Some(codename)) = (e.record.created_at, e.record.codename.clone())
            else {
                continue;
            };
            if h.ids() != harness::IdPolicy::Reported {
                continue;
            }
            let launch = harness::Launch {
                dir: &e.record.worktree,
                since,
                codename: &codename,
            };
            if let Some(id) = h.reported_id(&*self.sys, &launch, &taken) {
                e.record.session_id = Some(id.clone());
                if ledger.write(&mut e).is_ok() {
                    taken.push(id);
                }
            }
        }
    }

    /// Whether yo runs inside a session of any harness.
    pub fn inside_session(&self) -> bool {
        self.harnesses.iter().any(|h| h.inside(&*self.sys))
    }

    /// Whether yo runs inside a session in a shared server
    /// ([`harness::LiveSession::shared`]).
    pub fn inside_shared(&self) -> bool {
        self.own_session_of()
            .is_some_and(|(h, id)| self.is_shared(h, &id))
    }

    /// Whether `h`'s session `id` runs in a shared server.
    fn is_shared(&self, h: &dyn Harness, id: &str) -> bool {
        h.live(&*self.sys)
            .iter()
            .any(|l| l.id == id && l.shared.is_some())
    }

    /// `var`, when it's this session's own: inside a shared server or a
    /// background session, the environment is the server's, so its tab and
    /// record are another's.
    fn own_env(&self, var: &str) -> Option<String> {
        self.sys.env_nonempty(var).filter(|_| !self.env_foreign())
    }

    /// Whether yo runs where the environment isn't its session's own: in a
    /// shared server, or a background session
    /// ([`harness::Harness::in_background`]).
    pub fn env_foreign(&self) -> bool {
        self.harnesses.iter().any(|h| h.in_background(&*self.sys)) || self.inside_shared()
    }

    /// The pane yo runs in, as the runner showing it names it (iTerm:
    /// `ITERM_SESSION_ID`). `None` outside any, or inside a shared server or a
    /// background session, whose environment is another session's. Runners can nest (tmux in
    /// iTerm sets both variables), so the first kind in
    /// [`runner::RunnerKind::ALL`] that finds one wins: an inner runner is
    /// listed before an outer one.
    pub fn own_pane(&self) -> Option<runner::OwnPane> {
        runner::RunnerKind::ALL
            .iter()
            .find_map(|&k| {
                k.own_pane(&*self.sys)
                    .map(|id| runner::OwnPane { runner: k, id })
            })
            .filter(|_| !self.env_foreign())
    }

    /// The runner a new session launches on: `set`, as the `runner`
    /// setting or `--runner` gives it ([`registry::Registry::runner`]);
    /// else tmux when yo runs inside tmux, iTerm on macOS, tmux elsewhere.
    pub fn launch_runner(&self, set: Option<runner::RunnerKind>) -> runner::RunnerKind {
        set.unwrap_or_else(|| {
            if self
                .own_pane()
                .is_some_and(|p| p.runner == runner::RunnerKind::Tmux)
            {
                runner::RunnerKind::Tmux
            } else if self.sys.os() == "macos" {
                runner::RunnerKind::Iterm
            } else {
                runner::RunnerKind::Tmux
            }
        })
    }

    /// The ledger record yo launched this session for (`YO_SESSION_KEY`).
    pub fn own_key_env(&self) -> Option<String> {
        self.own_env("YO_SESSION_KEY")
    }

    /// The session yo runs inside, and its harness. The environment can
    /// name more than one: a shared server hands its commands the one it
    /// was started with, another session's id included. So one that runs in
    /// a shared server wins; else the first.
    pub fn own_session_of(&self) -> Option<(&dyn Harness, String)> {
        let mut all: Vec<(&dyn Harness, String)> = self
            .harnesses
            .iter()
            .filter_map(|h| h.own_session(&*self.sys).map(|id| (&**h, id)))
            .collect();
        let pick = match all.len() {
            0 => return None,
            1 => 0,
            _ => all
                .iter()
                .position(|(h, id)| self.is_shared(*h, id))
                .unwrap_or(0),
        };
        Some(all.swap_remove(pick))
    }

    /// The id of [`Ctx::own_session_of`].
    pub fn own_session(&self) -> Option<String> {
        self.own_session_of().map(|(_, id)| id)
    }

    /// Records the live sessions in registered clones' worktrees that the
    /// ledger doesn't know ([`Ledger::sync`]), each new one with the runner
    /// that shows it. `shown`: what the runners show, asked of `runners`
    /// only if a new record needs it, and kept for the caller.
    pub fn sync_live(
        &self,
        live: &[LiveSession],
        runners: &runner::Runners<'_>,
        shown: &std::cell::OnceCell<runner::Shown>,
    ) -> Result<Vec<ledger::Adopted>> {
        self.ledger().sync(&self.sync_clones(), live, &mut |l| {
            runner::showing(
                &*self.sys,
                shown.get_or_init(|| runners.shown(&*self.sys)),
                l,
            )
        })
    }

    /// The registered clones, for [`Ledger::sync`].
    pub fn sync_clones(&self) -> Vec<SyncClone> {
        self.registry
            .repos()
            .iter()
            .map(|r| SyncClone {
                path: r.path.clone(),
                repo: r.key.clone(),
                title_prefix: self.registry.title_prefix(r),
                profile: r.profile.clone(),
            })
            .collect()
    }
}

/// Writes a file through a temporary file beside it and a rename, so a
/// reader never sees half of it. Makes the directory first. The temporary
/// name is this process's own, so two writers can't share one, and a file
/// that's there keeps its mode (a config, or `~/.claude.json`, may be
/// private).
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = std::path::PathBuf::from(tmp);
    let done = fs::write(&tmp, data)
        .and_then(|()| match fs::metadata(path) {
            Ok(m) => fs::set_permissions(&tmp, m.permissions()),
            Err(_) => Ok(()),
        })
        .and_then(|()| fs::rename(&tmp, path));
    if let Err(e) = done {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(path, e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeSys, TempDir};

    #[test]
    fn atomic_writes_keep_the_mode_and_leave_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempDir::new().unwrap();
        let f = t.path().join("d/f.json");
        write_atomic(&f, b"one").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
        write_atomic(&f, b"two").unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), "two");
        assert_eq!(
            fs::metadata(&f).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(t.path().join("d")).unwrap().count(), 1);
    }

    #[test]
    fn sync_clones_carry_prefixes_and_profiles() {
        let t = TempDir::new().unwrap();
        let cfg = t.path().join("config.json");
        fs::write(
            &cfg,
            r#"{"profiles": {"p": {"repos": {"b": {"path": "/b"}}}},
                "repos": {"a": {"path": "/a"}, "c": {"path": "/c", "titlePrefix": "C: "}}}"#,
        )
        .unwrap();
        let sys = FakeSys::new(t.path());
        sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
        let ctx = Ctx::load(Arc::new(sys), t.path()).unwrap();
        let got: Vec<(String, String, Option<String>)> = ctx
            .sync_clones()
            .into_iter()
            .map(|c| (c.repo, c.title_prefix, c.profile))
            .collect();
        assert_eq!(
            got,
            [
                ("a".into(), String::new(), None),
                ("c".into(), "C: ".into(), None),
                ("b".into(), "[b] ".into(), Some("p".into())),
            ]
        );
        assert!(ctx.live().is_empty());
    }
}
