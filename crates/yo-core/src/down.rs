//! `yo down`: tearing down the session yo runs in. In a yo worktree, the
//! worktree is removed (its branch kept), its record dropped and its tab
//! closed; anywhere else, nothing on disk is touched. bash's `cmd_down`.
//!
//! Its session is ended too, if it's still running: closing a tab doesn't
//! always end it (see "Closing a tab" in [`crate::runner::iterm`]). Run
//! from a shell (the tab's CLI, a split), `down` ends it before closing the
//! tab, but only when it's in this tab (its recorded tab is the one yo runs
//! in): a session in another tab is left running, and said so. Run from
//! inside it, a detached helper ends it once the tab has had time to close.
//!
//! What it refuses, it refuses while planning, before anything changes:
//! an agent's home, a repo it can't identify, and with `--yes` but not
//! `--discard`, uncommitted work.
//!
//! `yo down NAME` ([`plan_down_named`]) tears down another session, from
//! outside it, by its record: it ends the session if it's running, removes
//! its worktree as above, drops its record, and closes its recorded tab
//! (every member of it, a workgroup's CLI too). A session still working
//! is asked about, and refused with `--yes`. One whose harness can't say
//! whether it's working (Codex) is quit first the way a person would, by
//! typing into its terminal ([`crate::harness::QuitKeys`]), where yo can
//! reach it there; with `--yes`, one it can't reach, or that doesn't exit,
//! is refused. A recorded tab is closed only
//! once yo confirms it's still that session's: tab ids are a window's id
//! and a small number, so after iTerm restarts, an old record's tab may be
//! someone else's. [`plan_down_children`] tears down the sessions this one
//! started (`yo down --children`), and [`plan_down_children_of`] those
//! another started (`yo tui`).
//!
//! A session in a server shared with others ([`LiveSession::shared`]) is
//! never ended: `down` says it's left running and goes on. `down NAME
//! --yes` refuses it, and `--children` skips it.

use std::path::{Path, PathBuf};

use crate::harness::{BgCall, LiveSession, LiveStatus, ServerCall};
use crate::ledger::{Entry, Key, Record};
use crate::plan::{Action, Note, Plan};
use crate::registry::Mode;
use crate::runner::{RunnerKind, Runners, Seen, Sought, Tabs, tty_of};
use crate::{Ctx, Error, Result, git, submodules};

#[derive(Clone, Copy, Debug, Default)]
pub struct DownOpts {
    /// Don't ask (from inside the session, where nobody can answer).
    pub yes: bool,
    /// With `yes`: lose uncommitted work.
    pub discard: bool,
}

/// What `down` found, for the CLI to show and ask about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Not a yo worktree: nothing on disk is ours.
    InPlace {
        dir: PathBuf,
        /// The one ledger record for this session here, if there is one.
        key: Option<Key>,
    },
    Worktree {
        repo: String,
        worktree: PathBuf,
        branch: String,
        /// `git status --porcelain` lines: lost if it goes ahead.
        dirty: Vec<String>,
        /// Commits not on the base: kept on the branch.
        unpushed: Vec<String>,
        /// `<remote>/<base>`.
        base: String,
    },
}

/// What `down` says of a session in a shared server, which it leaves alone.
fn left_shared(harness: &str, how: &str) -> String {
    format!(
        "its {harness} session runs in a background server shared with other sessions, so yo leaves it running: {how}"
    )
}

pub fn plan_down(
    ctx: &Ctx,
    runners: &Runners<'_>,
    cwd: &Path,
    o: DownOpts,
) -> Result<(Found, Plan)> {
    let sys = &*ctx.sys;
    let top = git::git(sys, cwd, &["rev-parse", "--show-toplevel"]).map(PathBuf::from);
    let is_worktree = top.as_deref().is_some_and(is_yo_worktree);
    let mut plan = Plan::default();

    let Some(top) = top.filter(|_| is_worktree) else {
        let dir = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        let key = here_key(ctx, runners, &dir)?;
        let rec = key.as_ref().and_then(|k| record(ctx, k));
        if let Some(k) = &key {
            plan.actions.push(Action::DropRecord(k.clone()));
        }
        end_and_close(ctx, runners, rec.as_ref(), &mut plan);
        return Ok((Found::InPlace { dir, key }, plan));
    };

    let found = remove_worktree(ctx, &top, o, &mut plan)?;
    let key = Key::for_worktree(&sys.home(), &top);
    let rec = record(ctx, &key);
    plan.actions.push(Action::DropRecord(key));
    end_and_close(ctx, runners, rec.as_ref(), &mut plan);
    Ok((found, plan))
}

/// Whether `top` is a yo worktree: under a `<repo>-worktrees` directory.
fn is_yo_worktree(top: &Path) -> bool {
    top.parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n.to_string_lossy().ends_with("-worktrees"))
}

/// Plans removing yo worktree `top` (its branch kept), after its refusals.
fn remove_worktree(ctx: &Ctx, top: &Path, o: DownOpts, plan: &mut Plan) -> Result<Found> {
    let sys = &*ctx.sys;
    let ledger = ctx.ledger();
    if let Ok(Some(e)) = ledger.get(&top.to_string_lossy())
        && e.record.home
    {
        let agent = e.record.agent.as_deref().unwrap_or("an agent");
        return Err(Error::Refused(format!(
            "this is {agent}'s home checkout, which yo keeps; quit the session with /exit instead"
        )));
    }
    let repo = ctx
        .registry
        .detect_repo(sys, top)
        .ok_or_else(|| Error::Refused("couldn't identify the repo from its remotes".into()))?;
    let branch =
        git::git(sys, top, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|| "?".into());
    let mut dirty = git::git_lines(sys, top, &["status", "--porcelain"]).unwrap_or_default();
    // Its submodules' work, lost with it: their repositories are under the
    // worktree's git dir.
    dirty.extend(submodules::check(sys, top).work);
    let upstream = git::remote_for(
        sys,
        &repo.path,
        ctx.registry.github_for(sys, repo).as_deref(),
    );
    let base = format!("{upstream}/{}", ctx.registry.base_ref(sys, repo));
    let unpushed = git::git_lines(sys, top, &["log", "--oneline", &format!("{base}..HEAD")])
        .unwrap_or_default();
    if o.yes && !dirty.is_empty() && !o.discard {
        let files: String = dirty.iter().map(|l| format!("\n        {l}")).collect();
        return Err(Error::Refused(format!(
            "refusing: these uncommitted changes would be lost:{files}\n    Commit or stash them, or pass --discard."
        )));
    }
    plan.actions.push(Action::RemoveWorktree {
        repo: repo.path.clone(),
        path: top.to_path_buf(),
        // Only when it was asked for (--discard, or yes at the prompt after
        // being shown the changes): git refuses a dirty worktree otherwise.
        // One with submodules is forced anyway, after a check, when it runs.
        force: !dirty.is_empty(),
    });
    plan.actions.push(Action::PruneWorktrees {
        repo: repo.path.clone(),
    });
    Ok(Found::Worktree {
        repo: repo.key.clone(),
        worktree: top.to_path_buf(),
        branch,
        dirty,
        unpushed,
        base,
    })
}

fn record(ctx: &Ctx, key: &Key) -> Option<Record> {
    ctx.ledger()
        .all()
        .into_iter()
        .find(|e| &e.key == key)
        .map(|e| e.record)
}

/// The last steps: ending the session if it's running (the record's, else
/// the one yo runs inside), then closing the tab.
fn end_and_close(ctx: &Ctx, runners: &Runners<'_>, rec: Option<&Record>, plan: &mut Plan) {
    let inside = ctx.own_session();
    let id = rec
        .and_then(|r| r.id().map(str::to_string))
        .or(inside.clone());
    let live = id.and_then(|id| ctx.live().into_iter().find(|l| l.id == id));
    // Inside it, yo may be in a tab that shows another member (a workgroup
    // showing CLI, with the chat reached by Remote Control), so the tab is
    // found by what was recorded too.
    let in_it = live
        .as_ref()
        .is_some_and(|l| inside.as_deref() == Some(l.id.as_str()));
    // The tab to close: the one yo runs in, if yo can tell which that is.
    let pane = ctx.own_pane();
    // From outside it, only a session in this very tab is ours to end: its
    // recorded tab is the one yo runs in. A `down` typed in some other shell
    // under the directory mustn't end a session in another tab.
    let here = || {
        let rec = rec?;
        let recorded = rec.tab()?;
        let p = pane.as_ref().filter(|p| p.runner == rec.runner())?;
        let mine = runners.get(p.runner).own_tab(&*ctx.sys, &p.id)?;
        Some(recorded == mine)
    };
    // Run inside it with no tab to close (another terminal), it stays: the
    // user ends it, as they would have before.
    let here = if in_it { None } else { here() };
    let ours = if in_it {
        pane.is_some()
    } else {
        here == Some(true)
    };
    // A background session is stopped through its harness, wherever yo
    // runs: it has no tab of its own, and its worktree is going. From
    // inside it, the stop ends yo too, so it comes last, detached, after
    // the tab taking it over (if one still is) is closed.
    if let Some(l) = &live
        && l.background.is_some()
    {
        let label = rec
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| l.id.clone());
        let stop = stop_background(ctx, rec, l, &label, in_it);
        if in_it {
            if let Some(r) = rec
                && let OtherTab::Close(t) = confirm_tab(
                    ctx,
                    r.runner(),
                    runners.get(r.runner()).tabs(&*ctx.sys).as_ref(),
                    r,
                    Some(l),
                )
            {
                plan.actions.push(Action::CloseTab {
                    runner: r.runner(),
                    tab: t,
                });
            }
            plan.actions.extend(stop);
            return;
        }
        plan.actions.extend(stop);
        plan.actions.push(Action::CloseOwnTab { pane, tab: None });
        return;
    }
    // A shared server is never ended; from inside it, nothing says which
    // tab is the session's, so none is closed.
    if let Some(l) = &live
        && let Some(how) = &l.shared
    {
        plan.notes.push(Note::Warn(left_shared(&l.harness, how)));
        if in_it {
            plan.notes.push(Note::Info(
                "its tab is left open: yo can't tell which it is (close it by hand)".into(),
            ));
            return;
        }
    }
    match live.filter(|l| l.shared.is_none()) {
        Some(l) if ours => plan.actions.push(Action::EndSession {
            harness: l.harness,
            id: l.id,
            pid: l.pid,
            after_close: pane.as_ref().filter(|_| in_it).map(|p| p.runner),
        }),
        Some(l) if !in_it => plan.notes.push(Note::Info(match here {
            Some(_) => format!(
                "its {} session (pid {}) isn't in this tab, so it's left running",
                l.harness, l.pid
            ),
            // No recorded tab (started before yo recorded them), or no
            // runner to ask: it can't be shown to be this tab's.
            None => format!(
                "its {} session (pid {}) is left running: yo can't tell it's in this tab",
                l.harness, l.pid
            ),
        })),
        _ => {}
    }
    // The recorded tab only as the pane's own runner gave it: another
    // runner's id means nothing to it.
    let tab = rec
        .filter(|r| in_it && pane.as_ref().is_none_or(|p| p.runner == r.runner()))
        .and_then(|r| r.tab().map(str::to_string));
    plan.actions.push(Action::CloseOwnTab { pane, tab });
}

/// The record for the session running in place in `dir`: the one
/// `YO_SESSION_KEY` names, else the one holding this session's id, else
/// the in-place record holding `dir` whose tab is the one yo runs in (the
/// tab's CLI, which has neither), else the only in-place record holding
/// `dir`. bash's `_yo_here_session_key`, plus the tab.
///
/// Several there and none of them picked is refused: closing the tab would
/// leave its session running with no tab and its record kept (#52).
fn here_key(ctx: &Ctx, runners: &Runners<'_>, dir: &Path) -> Result<Option<Key>> {
    if let Some(k) = ctx.own_key_env() {
        return Ok(Some(Key(k)));
    }
    let all = ctx.ledger().all();
    let id = ctx.own_session();
    if let Some(e) = all
        .iter()
        .rev()
        .find(|e| id.is_some() && e.record.session_id == id)
    {
        return Ok(Some(e.key.clone()));
    }
    let here: Vec<&Entry> = all
        .iter()
        .filter(|e| e.record.mode_or_default() == Mode::Here && dir.starts_with(&e.record.worktree))
        .collect();
    if let [one] = here.as_slice() {
        return Ok(Some(one.key.clone()));
    }
    if here.is_empty() {
        return Ok(None);
    }
    // Only asked with more than one to pick from: it's a round trip to iTerm.
    let mine = ctx
        .own_pane()
        .and_then(|p| runners.get(p.runner).own_tab(&*ctx.sys, &p.id));
    if let Some(e) = mine
        .as_deref()
        .and_then(|t| here.iter().find(|e| e.record.tab() == Some(t)))
    {
        return Ok(Some(e.key.clone()));
    }
    let names: String = here
        .iter()
        .map(|e| {
            let name = e.record.name.as_deref().unwrap_or(&e.key.0);
            format!("\n        {name}")
        })
        .collect();
    Err(Error::Refused(format!(
        "refusing: yo can't tell which of the sessions in place here is this one:{names}\n    Run yo down from the session's own tab, or yo forget the one to drop."
    )))
}

/// What a session is doing, for `yo down NAME`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    NotRunning,
    /// Running, waiting for a prompt.
    Idle,
    /// Running, and its harness says it's working.
    Busy,
    /// Running, and its harness doesn't say whether it's working (Codex,
    /// with a rollout yo can't make out, or no id yet).
    Unknown,
}

impl Activity {
    /// Whether it may still be working: asked about, and refused with
    /// `--yes`.
    pub fn working(self) -> bool {
        matches!(self, Activity::Busy | Activity::Unknown)
    }
}

/// What happens to another session's tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtherTab {
    /// Closed: yo confirmed it's this session's.
    Close(String),
    /// No tab recorded (started before yo recorded them, or no runner).
    NoneRecorded,
    /// Its recorded tab isn't open.
    NotOpen,
    /// A tab with its recorded id is open, but nothing in it shows this
    /// session's title or terminal: left open.
    Unconfirmed(String),
    /// The runner couldn't say what it shows: left open.
    CantTell,
}

/// What `down NAME` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other {
    /// Its ledger key.
    pub key: Key,
    pub name: String,
    pub found: Found,
    pub activity: Activity,
    /// The runner its record names, which shows its tab.
    pub runner: RunnerKind,
    pub tab: OtherTab,
    /// For one whose harness can't say whether it's working: why yo can't
    /// quit it by typing into it, if it can't.
    pub cant_quit: Option<String>,
    /// It runs in a shared server, which `down` leaves running.
    pub shared: bool,
}

/// What `down NAME` would do to session `e`, from outside it: end it if
/// it's running, remove its worktree (if it's a yo worktree still there)
/// and drop its record, then close its tab, in that order, so the tab
/// closes last even if it's the one yo runs in. A session whose harness
/// can't say whether it's working is quit first, by typing into its
/// terminal, where its tab shows it. With `yes`, a session still working
/// is refused, like uncommitted work, and so is one that may be and can't
/// be quit that way.
pub fn plan_down_named(
    ctx: &Ctx,
    runners: &Runners<'_>,
    e: &Entry,
    o: DownOpts,
) -> Result<(Other, Plan)> {
    plan_named(ctx, runners, e, o, o.yes)
}

/// [`plan_down_named`], refusing what `--yes` refuses only with `refuse`
/// (`--children` skips those instead). `o.yes` still says nobody was
/// asked: a quit that fails then stops the teardown, rather than going on
/// to end it.
fn plan_named(
    ctx: &Ctx,
    runners: &Runners<'_>,
    e: &Entry,
    o: DownOpts,
    refuse: bool,
) -> Result<(Other, Plan)> {
    let sys = &*ctx.sys;
    let rec = &e.record;
    let name = rec.name.clone().unwrap_or_else(|| e.key.0.clone());
    if rec.home {
        let agent = rec.agent.as_deref().unwrap_or("an agent");
        return Err(Error::Refused(format!(
            "{name} is {agent}'s home, which yo keeps; quit its session with /exit instead"
        )));
    }
    if rec.id().is_some() && rec.id() == ctx.own_session().as_deref() {
        return Err(Error::Refused(format!(
            "{name} is this session: run yo down without a name"
        )));
    }
    let Some((live, activity)) = running(ctx, rec) else {
        return Err(Error::Refused(format!(
            "this session runs in {name}'s worktree: run yo down from outside it"
        )));
    };
    // The tab is looked at before anything changes: once its session has
    // ended, a hidden one can't be told from a stale tab.
    let runner = rec.runner();
    let shown = runners.get(runner).tabs(sys);
    let tab = confirm_tab(ctx, runner, shown.as_ref(), rec, live.as_ref());
    let shared = live.as_ref().and_then(|l| {
        l.shared
            .as_ref()
            .map(|how| (l.harness.clone(), how.clone()))
    });
    // One in a shared server is refused below, saying how to deal with it.
    if refuse && activity == Activity::Busy && shared.is_none() {
        return Err(Error::Refused(format!("refusing: {name} is still working")));
    }
    // A harness that's quit by typing (Codex, which a signal leaves its
    // terminal in a mess) is quit that way wherever yo can, idle or not;
    // one that can't say whether it's working, whenever it's running.
    let typed = live
        .as_ref()
        .and_then(|l| ctx.harness(&l.harness).ok())
        .is_some_and(|h| h.quit_keys().is_some());
    let quit = (shared.is_none()
        && (activity == Activity::Unknown || (typed && activity != Activity::NotRunning)))
        .then(|| quit_session(ctx, runner, shown.as_ref(), live.as_ref(), &tab, !o.yes));
    let cant_quit = match &shared {
        Some((_, how)) => Some(format!(
            "it runs in a background server shared with other sessions ({how})"
        )),
        // Known to be idle or working, it's ended instead, as a Claude one is.
        None if activity != Activity::Unknown => None,
        None => quit.as_ref().and_then(|q| q.as_ref().err().cloned()),
    };
    if refuse && let Some(why) = &cant_quit {
        let what = match activity {
            Activity::Unknown => {
                format!("yo can't tell whether {name} is still working, and can't quit it")
            }
            _ => format!("yo can't quit {name}"),
        };
        return Err(Error::Refused(format!(
            "refusing: {what}: {why}; without --yes, yo asks"
        )));
    }

    let mut plan = Plan::default();
    if let Some(Ok(q)) = quit {
        plan.actions.push(q);
    }
    if let Some((harness, how)) = &shared {
        plan.notes.push(Note::Warn(left_shared(harness, how)));
    }
    if let Some(l) = live.filter(|l| l.shared.is_none()) {
        plan.actions
            .push(match stop_background(ctx, Some(rec), &l, &name, false) {
                Some(stop) => stop,
                None => Action::EndSession {
                    harness: l.harness,
                    id: l.id,
                    pid: l.pid,
                    after_close: None,
                },
            });
    }
    // Only a yo worktree whose checkout is still the recorded directory is
    // removed; anything else on disk is left as it is.
    let wt = &rec.worktree;
    let top = (rec.mode_or_default() == Mode::Worktree && is_yo_worktree(wt) && wt.is_dir())
        .then(|| git::git(sys, wt, &["rev-parse", "--show-toplevel"]).map(PathBuf::from))
        .flatten()
        .filter(|t| t == wt);
    let found = match top {
        Some(top) => remove_worktree(ctx, &top, o, &mut plan)?,
        None => Found::InPlace {
            dir: wt.clone(),
            key: Some(e.key.clone()),
        },
    };
    plan.actions.push(Action::DropRecord(e.key.clone()));
    if let OtherTab::Close(t) = &tab {
        plan.actions.push(Action::CloseTab {
            runner,
            tab: t.clone(),
        });
    }
    Ok((
        Other {
            key: e.key.clone(),
            name,
            found,
            activity,
            runner,
            tab,
            cant_quit,
            shared: shared.is_some(),
        },
        plan,
    ))
}

/// How to stop `l`, if its harness runs it in the background: through the
/// harness (`claude stop`), not a signal, which its supervisor would answer
/// by starting it again. `rec`: its record, for the command it runs on.
fn stop_background(
    ctx: &Ctx,
    rec: Option<&Record>,
    l: &LiveSession,
    label: &str,
    detached: bool,
) -> Option<Action> {
    let bg = l.background.as_deref()?;
    let h = ctx.harness(&l.harness).ok()?;
    let b = h.background()?;
    let repo = rec
        .and_then(|r| r.repo.as_deref())
        .and_then(|k| ctx.registry.repo(k));
    let picked = rec
        .and_then(|r| r.profile.as_deref())
        .filter(|p| ctx.registry.profile(p).is_some());
    let mut call = b.stop(&h.command(&ctx.registry, repo, picked), bg);
    // From inside it, yo is one of its turn's commands: a server's stop
    // leaves the turn to end, rather than cut yo short.
    if let BgCall::Server(ServerCall::Stop { ending, .. }) = &mut call {
        *ending = detached;
    }
    Some(Action::StopBackground {
        harness: l.harness.clone(),
        label: label.to_string(),
        call,
        detached,
    })
}

/// How to quit `live`, which may be working, the way a person would
/// ([`crate::harness::Harness::quit_keys`]): only where yo can type into
/// it, so its tab is confirmed as its own and shows its terminal. Else
/// why not. `fallback`: see [`Action::QuitSession`].
fn quit_session(
    ctx: &Ctx,
    runner: RunnerKind,
    shown: Option<&Tabs>,
    live: Option<&LiveSession>,
    tab: &OtherTab,
    fallback: bool,
) -> std::result::Result<Action, String> {
    let Some(l) = live else {
        return Err("no session id is recorded for it yet, so yo can't find it".into());
    };
    let keys = ctx
        .harness(&l.harness)
        .ok()
        .and_then(|h| h.quit_keys())
        .ok_or_else(|| format!("yo has no way to quit {} sessions for you", l.harness))?;
    let tty = tty_of(&*ctx.sys, l.pid).ok_or("it has no terminal")?;
    let t = match tab {
        OtherTab::Close(t) => t,
        OtherTab::NoneRecorded => return Err("no tab is recorded for it".into()),
        OtherTab::NotOpen => return Err("its recorded tab isn't open".into()),
        OtherTab::Unconfirmed(_) => return Err("its recorded tab no longer shows it".into()),
        OtherTab::CantTell => return Err(format!("yo can't see {}'s tabs", runner.name())),
    };
    // Confirmed, but hidden there: its tab shows something else, which
    // would get the typing.
    let sought = Sought {
        tab: t,
        tty: Some(&tty),
        title: None,
    };
    if shown.map(|s| runner.seen(s, &sought)) != Some(Seen::InView) {
        return Err(format!(
            "its tab is showing something else ({})",
            runner.hidden_view()
        ));
    }
    Ok(Action::QuitSession {
        runner,
        harness: l.harness.clone(),
        id: l.id.clone(),
        pid: l.pid,
        tty,
        keys,
        fallback,
    })
}

/// The session running for `rec`, and what it's doing. By its id; else,
/// for a worktree, any session running in it (as sweep keeps a worktree a
/// live session holds), whose id yo can't match, so it may be working;
/// else, with no id yet from a harness that reports its own later (Codex,
/// before its first message), yo can't tell. A session in place is never
/// found by directory: others run in the same checkout. `None` when yo's
/// own session runs in the worktree, whoever else does too: removing it
/// would pull the checkout out from under yo.
fn running(ctx: &Ctx, rec: &Record) -> Option<(Option<LiveSession>, Activity)> {
    let live = ctx.live();
    let own = ctx.own_session();
    let inside: Vec<&LiveSession> = if rec.mode_or_default() == Mode::Worktree {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let wt = real(&rec.worktree);
        live.iter()
            .filter(|l| !l.cwd.as_os_str().is_empty() && real(&l.cwd).starts_with(&wt))
            .collect()
    } else {
        Vec::new()
    };
    // Checked first, even when the record's own session is found by id.
    if inside.iter().any(|l| own.as_deref() == Some(l.id.as_str())) {
        return None;
    }
    if let Some(l) = rec.id().and_then(|id| live.iter().find(|l| l.id == id)) {
        // One blocked on a question is mid-turn: busy.
        let a = match l.status {
            Some(LiveStatus::Idle) => Activity::Idle,
            Some(_) => Activity::Busy,
            None => Activity::Unknown,
        };
        return Some((Some(l.clone()), a));
    }
    if let Some(l) = inside.first() {
        return Some((Some((*l).clone()), Activity::Unknown));
    }
    let reports = crate::harness::all().iter().any(|h| {
        h.name() == rec.harness.as_deref().unwrap_or(crate::harness::DEFAULT)
            && h.ids() == crate::harness::IdPolicy::Reported
    });
    if rec.id().is_none() && reports {
        return Some((None, Activity::Unknown));
    }
    Some((None, Activity::NotRunning))
}

/// Whether `rec`'s recorded tab is open and still its own, as its runner
/// (`runner`, showing `shown`) sees it: in view there, or hidden in it.
fn confirm_tab(
    ctx: &Ctx,
    runner: RunnerKind,
    shown: Option<&Tabs>,
    rec: &Record,
    live: Option<&LiveSession>,
) -> OtherTab {
    let Some(tab) = rec.tab() else {
        return OtherTab::NoneRecorded;
    };
    let Some(shown) = shown else {
        return OtherTab::CantTell;
    };
    // A background session's tab is one taking it over, and its own only
    // while it still is.
    if let Some(bg) = live.and_then(|l| l.background.as_deref())
        && let Some(b) = live
            .and_then(|l| ctx.harness(&l.harness).ok())
            .and_then(|h| h.background())
    {
        return match crate::background::takeover_tty(ctx, b, shown, tab, bg) {
            Some(_) => OtherTab::Close(tab.to_string()),
            None if shown.tabs.iter().any(|t| t == tab) => OtherTab::Unconfirmed(tab.to_string()),
            None => OtherTab::NotOpen,
        };
    }
    let tty = live.and_then(|l| tty_of(&*ctx.sys, l.pid));
    let sought = Sought {
        tab,
        tty: tty.as_deref(),
        title: rec.title.as_deref().filter(|t| !t.is_empty()),
    };
    match runner.seen(shown, &sought) {
        Seen::InView | Seen::Hidden => OtherTab::Close(tab.to_string()),
        Seen::Unconfirmed => OtherTab::Unconfirmed(tab.to_string()),
        Seen::Closed => OtherTab::NotOpen,
    }
}

/// Why `--children` leaves a child alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// It may still be working: busy (`None`), or yo can't tell and can't
    /// quit it, for this reason.
    Working(Option<String>),
    /// Uncommitted work, and no `--discard`.
    Uncommitted(Vec<String>),
    /// `down` refuses it (an agent's home, an unknown repo).
    Refused(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub name: String,
    pub why: Skip,
}

/// What `down --children` found.
#[derive(Clone, Debug, Default)]
pub struct Children {
    /// Each child to tear down, with its plan.
    pub go: Vec<(Other, Plan)>,
    pub skipped: Vec<Skipped>,
}

/// `down --children`: the sessions this one started
/// ([`crate::session::started_from`]), each
/// planned as `down NAME` would (one yo can't tell is working quit the
/// same way), but those that may still be working, or would lose
/// uncommitted work without `o.discard`, or that `down` refuses, are
/// skipped rather than asked about one by one. Any other error (yo
/// couldn't read its own state) stops it, before anything has changed:
/// planning changes nothing, and a broken ledger isn't a child to skip.
pub fn plan_down_children(ctx: &Ctx, runners: &Runners<'_>, o: DownOpts) -> Result<Children> {
    let mut c = Children::default();
    for e in children(ctx)? {
        plan_child(ctx, runners, e, o, &mut c)?;
    }
    Ok(c)
}

/// [`plan_down_children`] for the sessions `session` (a name or an id)
/// started, from outside it (`yo tui`'s down of a session's children).
/// With `only` (ledger keys: the children a preview listed), a child that
/// would go but isn't among them is skipped instead, so one started since
/// the preview is left alone. Planned afresh, so one in `only` that's
/// working or dirty now is skipped for that.
pub fn plan_down_children_of(
    ctx: &Ctx,
    runners: &Runners<'_>,
    session: &str,
    o: DownOpts,
    only: Option<&[String]>,
) -> Result<Children> {
    let mut c = Children::default();
    for e in crate::session::started_from(ctx, session) {
        plan_child(ctx, runners, e, o, &mut c)?;
    }
    if let Some(only) = only {
        let (go, unseen) = std::mem::take(&mut c.go)
            .into_iter()
            .partition(|(o, _)| only.contains(&o.key.0));
        c.go = go;
        c.skipped.extend(unseen.into_iter().map(|(o, _)| Skipped {
            name: o.name,
            why: Skip::Refused("not in the preview".into()),
        }));
    }
    Ok(c)
}

/// One child, planned or skipped.
fn plan_child(
    ctx: &Ctx,
    runners: &Runners<'_>,
    e: Entry,
    o: DownOpts,
    c: &mut Children,
) -> Result<()> {
    // Uncommitted work is checked here, not refused.
    let each = DownOpts {
        yes: o.yes,
        discard: true,
    };
    let name = e.record.name.clone().unwrap_or_else(|| e.key.0.clone());
    let why = match plan_named(ctx, runners, &e, each, false) {
        Ok((o, _)) if o.activity == Activity::Busy => Skip::Working(None),
        Ok((
            Other {
                cant_quit: Some(why),
                ..
            },
            _,
        )) => Skip::Working(Some(why)),
        Ok((
            Other {
                found: Found::Worktree { dirty, .. },
                ..
            },
            _,
        )) if !dirty.is_empty() && !o.discard => Skip::Uncommitted(dirty),
        Ok(p) => {
            c.go.push(p);
            return Ok(());
        }
        Err(Error::Refused(m)) => Skip::Refused(m),
        Err(err) => return Err(err),
    };
    c.skipped.push(Skipped { name, why });
    Ok(())
}

/// The sessions this one started ([`crate::session::started_from`]).
/// Refused outside a session.
pub fn children(ctx: &Ctx) -> Result<Vec<Entry>> {
    let Some(id) = ctx.own_session() else {
        return Err(Error::Refused(
            "not inside a session: --children finds the sessions this one started".into(),
        ));
    };
    Ok(crate::session::started_from(ctx, &id))
}

/// What `down` says of a worktree it would remove: where it is, and what's
/// lost or kept. A line each, indented, as the CLI prints them and the TUI
/// shows them.
pub fn worktree_lines(
    repo: &str,
    worktree: &Path,
    branch: &str,
    dirty: &[String],
    unpushed: &[String],
    base: &str,
) -> Vec<String> {
    let mut l = vec![
        format!("  repo:     {repo}"),
        format!("  worktree: {}", worktree.display()),
        format!("  branch:   {branch}   (KEPT — not deleted)"),
    ];
    if !dirty.is_empty() {
        l.push(String::new());
        l.push("  !!  UNCOMMITTED / untracked changes — these will be LOST:".into());
        l.extend(dirty.iter().map(|d| format!("        {d}")));
    }
    if !unpushed.is_empty() {
        l.push(String::new());
        l.push(format!(
            "  *   commits not on {base} (preserved on branch '{branch}'):"
        ));
        l.extend(unpushed.iter().map(|u| format!("        {u}")));
    }
    l
}

/// A plan's notes, a line each, indented.
pub fn note_lines(notes: &[Note]) -> Vec<String> {
    notes
        .iter()
        .map(|n| {
            let (Note::Info(t) | Note::Detail(t) | Note::Warn(t)) = n;
            format!("  {t}")
        })
        .collect()
}

/// What happens to another session, as `down NAME` and `--children` say
/// it (their dry run), a line each, indented.
pub fn describe(o: &Other, plan: &Plan) -> Vec<String> {
    let mut l = Vec::new();
    match &o.found {
        Found::Worktree {
            repo,
            worktree,
            branch,
            dirty,
            unpushed,
            base,
        } => {
            l.extend(worktree_lines(
                repo, worktree, branch, dirty, unpushed, base,
            ));
            l.push(String::new());
        }
        Found::InPlace { dir, .. } => l.push(format!(
            "  leave {} exactly as it is (not a yo worktree to remove)",
            dir.display()
        )),
    }
    if let Some(k) = plan.actions.iter().find_map(|a| match a {
        Action::DropRecord(k) => Some(k),
        _ => None,
    }) {
        l.push(format!("  forget it in yo's session ledger ({})", k.0));
    }
    let quit = plan.actions.iter().find_map(|a| match a {
        Action::QuitSession {
            harness, pid, keys, ..
        } => Some((harness, pid, &keys.line)),
        _ => None,
    });
    if let Some((harness, pid, line)) = quit {
        let how = match o.activity {
            Activity::Idle => "idle",
            Activity::Busy => "STILL WORKING",
            _ => "yo can't tell whether it's still working",
        };
        l.push(format!(
            "  quit its {harness} session (pid {pid}) with {line}, typed into its tab ({how})"
        ));
    } else if let Some(harness) = plan.actions.iter().find_map(|a| match a {
        Action::StopBackground { harness, .. } => Some(harness),
        _ => None,
    }) {
        let how = match o.activity {
            Activity::Idle => "idle",
            Activity::Busy => "STILL WORKING",
            _ => "running; yo can't tell whether it's still working",
        };
        l.push(format!(
            "  stop its {harness} background session ({how}), keeping its conversation"
        ));
    } else if let Some((harness, pid)) = plan.actions.iter().find_map(|a| match a {
        Action::EndSession { harness, pid, .. } => Some((harness, pid)),
        _ => None,
    }) {
        let how = match o.activity {
            Activity::Idle => "idle",
            Activity::Busy => "STILL WORKING",
            _ => "running; yo can't tell whether it's still working",
        };
        l.push(format!("  end its {harness} session (pid {pid}), {how}"));
        if let Some(why) = &o.cant_quit {
            l.push(format!("    (yo can't quit it gently instead: {why})"));
        }
    } else if o.activity == Activity::Unknown && !o.shared {
        l.push("  (it may still be running: no session id recorded yet, so yo can't tell)".into());
    }
    let bg = plan
        .actions
        .iter()
        .any(|a| matches!(a, Action::StopBackground { .. }));
    l.push(match &o.tab {
        OtherTab::Close(t) => format!("  close its {} tab ({t})", o.runner.name()),
        OtherTab::NoneRecorded if bg => "  (no tab takes it over: none to close)".into(),
        OtherTab::NoneRecorded => "  (no tab recorded for it: none to close)".into(),
        OtherTab::NotOpen => "  (its tab is already closed)".into(),
        OtherTab::Unconfirmed(t) => format!(
            "  leave tab {t} open: it no longer shows this session's title or terminal (close it by hand if it's this one's)"
        ),
        OtherTab::CantTell => format!(
            "  leave its tab as it is: yo can't see {}'s tabs (close it by hand if it's open)",
            o.runner.name()
        ),
    });
    l.extend(note_lines(&plan.notes));
    l
}

/// What `down --children` would do (`dry`) or is about to do: each child
/// to tear down, [`describe`]d under its heading, then those skipped.
pub fn children_lines(c: &Children, dry: bool) -> Vec<String> {
    let mut l = Vec::new();
    for (other, plan) in &c.go {
        l.push(if dry {
            format!("Tearing down {} would:", other.name)
        } else {
            format!("To tear down {}:", other.name)
        });
        l.extend(describe(other, plan));
        l.push(String::new());
    }
    l.extend(skipped_lines(&c.skipped));
    l
}

/// The children `--children` leaves alone, and why, under `Skipped:`;
/// nothing when there are none.
pub fn skipped_lines(skipped: &[Skipped]) -> Vec<String> {
    if skipped.is_empty() {
        return Vec::new();
    }
    let mut l = vec!["Skipped:".to_string()];
    for Skipped { name, why } in skipped {
        match why {
            Skip::Working(None) => l.push(format!("  {name}: may still be working")),
            Skip::Working(Some(why)) => l.push(format!(
                "  {name}: may still be working, and yo can't quit it: {why}"
            )),
            Skip::Uncommitted(files) => {
                l.push(format!(
                    "  {name}: uncommitted changes (--discard to lose them):"
                ));
                l.extend(files.iter().map(|f| format!("        {f}")));
            }
            Skip::Refused(m) => l.push(format!("  {name}: {}", m.replace('\n', "\n  "))),
        }
    }
    l
}

#[cfg(test)]
mod tests;
