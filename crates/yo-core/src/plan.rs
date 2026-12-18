//! Plans: what a command will do, before it does it. A command that changes
//! anything builds a [`Plan`] first; `--dry-run` shows it, tests assert on
//! it, and [`execute`] carries it out.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::end::{Ended, QUIT_WAIT, end_session, exits_within};
use crate::events::Via;
use crate::harness::{BgCall, Prep, QuitKeys};
use crate::ledger::{Entry, Key};
use crate::runner::{Focused, LaunchSpec, Launched, OwnPane, RunnerKind, Runners, Typed, tty_of};
use crate::sys::{CommandSpec, Sys};
use crate::{Ctx, Error, Result, git, submodules};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// What the caller should know, found while planning.
    pub notes: Vec<Note>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// A step, or something found.
    Info(String),
    /// A detail of the step before.
    Detail(String),
    Warn(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// `git fetch <remote> <refspec>` in the clone; `what` says it in words.
    Fetch {
        repo: PathBuf,
        remote: String,
        refspec: String,
        what: String,
    },
    AddWorktree {
        repo: PathBuf,
        path: PathBuf,
        branch: BranchSpec,
    },
    /// `branch.<b>.remote` and `branch.<b>.merge`, so `git pull` follows it.
    SetUpstream {
        repo: PathBuf,
        branch: String,
        remote: String,
        merge: String,
    },
    /// Gitignored files from the main clone that a worktree needs (`mirror`):
    /// each copied only if it's there, not in the worktree yet, and ignored
    /// by the worktree's git, so it can't be committed.
    MirrorFiles {
        from: PathBuf,
        to: PathBuf,
        files: Vec<String>,
    },
    /// A directory a session uses (its memory). `what` says which.
    MakeDir {
        path: PathBuf,
        what: String,
    },
    /// A file yo composes for a session (its settings layer).
    WriteFile {
        path: PathBuf,
        contents: String,
    },
    /// A harness's own setup.
    Prepare(Prep),
    /// A harness's setup that touches the harness's own files, done only
    /// when the person says yes to `question` (the caller asks, where it
    /// can ask). Otherwise, `otherwise` is said instead.
    Ask {
        question: String,
        prep: Prep,
        otherwise: String,
    },
    PutRecord(Box<Entry>),
    DropRecord(Key),
    /// `git worktree remove`; `force` only when losing uncommitted work was
    /// asked for. Without it, one with submodules (which git removes only
    /// forced) is checked right before, and forced only if nothing in it or
    /// them would be lost ([`remove_worktree`]).
    RemoveWorktree {
        repo: PathBuf,
        path: PathBuf,
        force: bool,
    },
    PruneWorktrees {
        repo: PathBuf,
    },
    /// Sweep's removal of one worktree: never forced, so git keeps one that
    /// turned dirty since it was classified (one with submodules is checked
    /// the same way first, then forced: [`remove_worktree`]); then its
    /// record goes, and its branch with `delete_branch`.
    SweepWorktree {
        repo: PathBuf,
        path: PathBuf,
        key: Key,
        delete_branch: Option<String>,
    },
    /// Moves an agent's home to the newest `<remote>/<base>`, unless it has
    /// uncommitted changes (then it stays where it is).
    RefreshHome {
        path: PathBuf,
        remote: String,
        base: String,
    },
    /// Closes the tab holding `pane`, the one yo runs in, through the
    /// runner that shows it, or else the tab `tab` its session was
    /// recorded in. `pane` `None`: not in one.
    CloseOwnTab {
        pane: Option<OwnPane>,
        tab: Option<String>,
    },
    /// Closes another session's tab (as its `runner` gave it), every member
    /// of it: only one yo confirmed is that session's while planning.
    CloseTab {
        runner: RunnerKind,
        tab: String,
    },
    /// Ends a running session (`harness`'s session `id`, process `pid`) the
    /// way a closed terminal would, in case closing its tab doesn't. With
    /// `after_close` (yo runs inside it, so ends with it), a detached
    /// `yo _end-session` does it once that runner's tab has had time to
    /// close ([`crate::end::after_close`]).
    EndSession {
        harness: String,
        id: String,
        pid: u32,
        after_close: Option<RunnerKind>,
    },
    /// Quits a running session (`harness`'s session `id`, process `pid`)
    /// the way a person would, by typing `keys` into its terminal `tty`,
    /// and waits up to [`QUIT_WAIT`] for it to exit: for one whose harness
    /// can't say whether it's working, before [`Action::EndSession`]. If it
    /// can't be reached or doesn't exit, `down` stops there, so this comes
    /// first and nothing has been torn down; unless `fallback` (a person
    /// said to tear it down anyway), when it says so and goes on, and
    /// `EndSession` ends it.
    QuitSession {
        /// The runner its record names, which types into it.
        runner: RunnerKind,
        harness: String,
        id: String,
        pid: u32,
        tty: String,
        keys: QuitKeys,
        fallback: bool,
    },
    Launch(LaunchSpec),
    /// A running session (process `pid`, on terminal `tty` if it has one):
    /// its tab brought forward, and `message` typed in. With `background`,
    /// `message` is typed into its terminal and its tab left where it is.
    Focus {
        /// The runner its record names, which reaches it.
        runner: RunnerKind,
        /// The harness it runs on, by name.
        harness: String,
        pid: u32,
        tty: Option<String>,
        /// The tab it was recorded in, for when its terminal isn't shown.
        tab: Option<String>,
        /// What the progress calls it.
        label: String,
        /// How else to reach it when there's no tab to find, as its
        /// harness says ([`crate::harness::Harness::reach_hint`]).
        reach: Option<String>,
        message: Option<String>,
        /// Typed without bringing its tab forward (only with a message).
        background: bool,
        /// No person is at its tab: what yo can't tell is safe to type
        /// unseen isn't typed ([`crate::reach::ResumeOpts::unattended`]).
        unattended: bool,
        /// It as its harness's relay reaches it, if it has one
        /// ([`crate::harness::Harness::relay`]): where `message` goes when
        /// yo can't find its tab.
        relay: Option<RelayTo>,
    },
    /// Starts a session in the background through its harness
    /// ([`crate::harness::Harness::background`]) with `call` (run in `dir`),
    /// which gives the session's background id, then records that id in
    /// `record`, with its session id once the harness has it. `woke`: a
    /// stopped one started again, as it was.
    StartBackground {
        harness: String,
        /// yo's name for it, for the progress.
        label: String,
        dir: PathBuf,
        call: BgCall,
        record: Key,
        woke: bool,
    },
    /// Stops `harness`'s background session (`call` stops it), keeping
    /// its conversation. `detached`: yo runs inside it, so the stop is
    /// left to happen once yo has finished.
    StopBackground {
        harness: String,
        label: String,
        call: BgCall,
        detached: bool,
    },
    /// `message` sent to `harness`'s background session `bg` as the
    /// person's next prompt, with no tab
    /// ([`crate::harness::Background::send`]); `command`: its harness's
    /// command, as configured for it.
    SendBackground {
        harness: String,
        label: String,
        bg: String,
        command: String,
        message: String,
    },
    /// Takes over `harness`'s background session `bg`: brings forward the
    /// tab it was taken over in (`launch.record`'s, if a tab there is
    /// still taking it over), else opens one with `launch`; then types
    /// `message`. With `background` (only with a message), the message is
    /// typed into such a tab without bringing it forward, or with none
    /// open, sent through the relay to `relay` if it's running.
    TakeOver {
        harness: String,
        bg: String,
        label: String,
        /// The tab it was last taken over in, in `launch.runner`.
        tab: Option<String>,
        launch: LaunchSpec,
        message: Option<String>,
        background: bool,
        /// See [`Action::Focus`]'s.
        unattended: bool,
        relay: Option<RelayTo>,
    },
    /// `message` sent through `harness`'s relay
    /// ([`crate::harness::Harness::relay`]) to its session `to`, which
    /// gets it as another session's, not its person's.
    Relay {
        harness: String,
        /// What the progress calls it.
        label: String,
        to: RelayTo,
        message: String,
    },
}

/// A running session as its harness's relay reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayTo {
    /// Its name, which the relay addresses it by.
    pub name: String,
    /// The harness's command the relay runs (shell words), as configured
    /// for the session's repo and profile when yo has its record, so the
    /// relay runs in the session's own environment (Claude's
    /// `CLAUDE_CONFIG_DIR`); else the harness's default.
    pub command: String,
}

/// The branch a new worktree checks out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchSpec {
    /// A local branch, as it is.
    Existing(String),
    /// A new local branch tracking `start` (a remote branch).
    Track { branch: String, start: String },
    /// A new branch from `start`.
    New { branch: String, start: String },
    /// No branch: a detached checkout of `start` (an agent's home).
    Detached(String),
}

impl BranchSpec {
    pub fn name(&self) -> &str {
        match self {
            BranchSpec::Existing(b)
            | BranchSpec::Track { branch: b, .. }
            | BranchSpec::New { branch: b, .. } => b,
            BranchSpec::Detached(_) => "",
        }
    }
}

/// Where a command's progress goes. The CLI prints it; the core never does.
pub trait Report {
    fn note(&mut self, note: &Note);
    /// An action is about to run.
    fn doing(&mut self, action: &Action);
    fn launched(&mut self, spec: &LaunchSpec, launched: &Launched);
    /// A yes-or-no question for the person. `false` where nobody can be
    /// asked (no terminal, or inside a session).
    fn ask(&mut self, _question: &str) -> bool {
        false
    }
}

/// Runs `plan`'s actions in order, stopping at the first that fails, each
/// through the runner it names. A ledger record that can't be written is
/// only a warning: the session still runs, and only `resume-all` loses it.
pub fn execute(ctx: &Ctx, plan: &Plan, runners: &Runners<'_>, out: &mut dyn Report) -> Result<()> {
    let sys = &*ctx.sys;
    for n in &plan.notes {
        out.note(n);
    }
    for a in &plan.actions {
        out.doing(a);
        match a {
            Action::Fetch {
                repo,
                remote,
                refspec,
                ..
            } => git::git_do(sys, repo, &["fetch", remote, refspec])?,
            Action::AddWorktree { repo, path, branch } => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
                }
                let p = path.to_string_lossy();
                match branch {
                    BranchSpec::Existing(b) => git::git_do(sys, repo, &["worktree", "add", &p, b])?,
                    BranchSpec::Track { branch, start } => git::git_do(
                        sys,
                        repo,
                        &["worktree", "add", "--track", "-b", branch, &p, start],
                    )?,
                    BranchSpec::New { branch, start } => {
                        git::git_do(sys, repo, &["worktree", "add", "-b", branch, &p, start])?;
                    }
                    BranchSpec::Detached(start) => {
                        git::git_do(
                            sys,
                            repo,
                            &["worktree", "add", "--quiet", "--detach", &p, start],
                        )?;
                    }
                }
            }
            Action::SetUpstream {
                repo,
                branch,
                remote,
                merge,
            } => {
                git::git_do(
                    sys,
                    repo,
                    &["config", &format!("branch.{branch}.remote"), remote],
                )?;
                git::git_do(
                    sys,
                    repo,
                    &["config", &format!("branch.{branch}.merge"), merge],
                )?;
            }
            Action::MirrorFiles { from, to, files } => {
                for n in mirror(sys, from, to, files) {
                    out.note(&n);
                }
            }
            Action::MakeDir { path, .. } => {
                fs::create_dir_all(path).map_err(|e| Error::io(path, e))?;
            }
            Action::WriteFile { path, contents } => {
                crate::write_atomic(path, contents.as_bytes())?;
            }
            Action::Prepare(p) => {
                if let Err(err) = p.run(sys) {
                    out.note(&Note::Warn(format!("{} ({err})", p.failed())));
                }
            }
            Action::Ask {
                question,
                prep,
                otherwise,
            } => {
                if out.ask(question) {
                    out.doing(&Action::Prepare(prep.clone()));
                    if let Err(err) = prep.run(sys) {
                        out.note(&Note::Warn(format!("{} ({err})", prep.failed())));
                    }
                } else {
                    out.note(&Note::Warn(otherwise.clone()));
                }
            }
            Action::PutRecord(e) => {
                if let Err(err) = ctx.ledger().write(&mut e.clone()) {
                    out.note(&Note::Warn(format!(
                        "couldn't record the session ({err}); resume-all won't know about it"
                    )));
                }
            }
            Action::DropRecord(k) => {
                let _ = ctx.ledger().drop(k);
            }
            Action::RemoveWorktree { repo, path, force } => {
                remove_worktree(sys, repo, path, *force)?;
            }
            Action::PruneWorktrees { repo } => {
                let _ = git::git(sys, repo, &["worktree", "prune"]);
            }
            Action::SweepWorktree {
                repo,
                path,
                key,
                delete_branch,
            } => {
                let name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Err(e) = remove_worktree(sys, repo, path, false)
                    && path.is_dir()
                {
                    out.note(&Note::Warn(format!("kept {name}: {e}")));
                    continue;
                }
                let _ = ctx.ledger().drop(key);
                out.note(&Note::Info(format!("removed {name}")));
                if let Some(b) = delete_branch {
                    // -D, not -d: a squash-merged branch isn't an ancestor of
                    // base, so -d refuses it. The reflog still has its tip.
                    if git::git(sys, repo, &["branch", "-D", b]).is_some() {
                        out.note(&Note::Detail(format!("deleted branch {b}")));
                    }
                }
            }
            Action::RefreshHome { path, remote, base } => {
                let at = format!("{remote}/{base}");
                let dirty = git::git_lines(sys, path, &["status", "--porcelain"])
                    .is_some_and(|l| !l.is_empty());
                if dirty {
                    out.note(&Note::Info(format!(
                        "note: {} has uncommitted changes; left at its current commit",
                        path.display()
                    )));
                } else {
                    let _ = git::git(sys, path, &["fetch", "--quiet", remote, base]);
                    if git::git(sys, path, &["checkout", "--quiet", "--detach", &at]).is_some() {
                        let sha = git::git(sys, path, &["rev-parse", "--short", "HEAD"])
                            .unwrap_or_default();
                        out.note(&Note::Info(format!("home at {at} ({sha})")));
                    } else {
                        out.note(&Note::Info(format!(
                            "note: couldn't move {} to {at}; left at its current commit",
                            path.display()
                        )));
                    }
                }
            }
            Action::CloseOwnTab { pane, tab } => match pane {
                None => out.note(&Note::Warn(format!(
                    "not running inside a {} session; no tab to close",
                    crate::runner::names()
                ))),
                Some(p) => {
                    let s = &p.id;
                    if !runners.get(p.runner).close_own_tab(sys, s, tab.as_deref()) {
                        out.note(&Note::Info(format!("dry close: the tab of {s}")));
                    }
                }
            },
            Action::CloseTab { runner, tab } => {
                if !runners.get(*runner).close_tab(sys, tab) {
                    out.note(&Note::Info(format!("dry close: tab {tab}")));
                }
            }
            Action::EndSession {
                harness,
                id,
                pid,
                after_close,
            } => {
                if !runners.ends_sessions() {
                    out.note(&Note::Info(format!(
                        "dry end: the {harness} session {id} (pid {pid})"
                    )));
                } else if let Some(kind) = after_close {
                    let helper = CommandSpec::new(sys.exe().to_string_lossy()).args([
                        "_end-session",
                        &format!("--runner={}", kind.as_str()),
                        id.as_str(),
                        &pid.to_string(),
                    ]);
                    if sys.cmd().spawn(&helper).is_err() {
                        out.note(&Note::Warn(format!(
                            "couldn't start yo _end-session; if {harness} (pid {pid}) outlives its tab, kill -HUP {pid}"
                        )));
                    }
                } else {
                    match end_session(ctx, id, *pid, Duration::ZERO) {
                        Ended::NotRunning => {}
                        Ended::By(_) => out.note(&Note::Info(format!(
                            "ended the {harness} session (pid {pid})"
                        ))),
                        Ended::Survived => out.note(&Note::Warn(format!(
                            "the {harness} session (pid {pid}) is still running after SIGTERM; kill -KILL {pid}"
                        ))),
                    }
                }
            }
            Action::QuitSession {
                runner,
                harness,
                id,
                pid,
                tty,
                keys,
                fallback,
            } => {
                let line = &keys.line;
                // Checked again just before typing: a prompt, or other
                // children's quits, may have come between planning and
                // now. Ended by then, its terminal may be another
                // session's, so nothing is typed.
                let alive = ctx.live().iter().any(|l| l.id == *id && l.pid == *pid);
                let on_it = alive && tty_of(sys, *pid).as_deref() == Some(tty.as_str());
                let typed = if on_it {
                    runners.get(*runner).type_line(sys, tty, &keys.clear, line)
                } else {
                    Typed::NotFound
                };
                let failed = match typed {
                    _ if !alive => {
                        out.note(&Note::Info(format!(
                            "the {harness} session (pid {pid}) has already exited"
                        )));
                        None
                    }
                    Typed::NotFound if !on_it => {
                        Some(format!("it's no longer on {tty}, so yo typed nothing"))
                    }
                    Typed::Dry => {
                        out.note(&Note::Info(format!("dry quit: type {line} into {tty}")));
                        None
                    }
                    Typed::NotFound => Some(format!(
                        "yo couldn't find its terminal ({tty}) in {} to type {line} into",
                        runner.name()
                    )),
                    Typed::Yes if exits_within(ctx, id, *pid, QUIT_WAIT) => {
                        out.note(&Note::Info(format!(
                            "the {harness} session (pid {pid}) exited"
                        )));
                        None
                    }
                    Typed::Yes => Some(format!(
                        "it's still running {}s after {line} (a dialog may be open in it, or a draft too long to clear went out as a prompt)",
                        QUIT_WAIT.as_secs()
                    )),
                };
                match failed {
                    None => {}
                    Some(why) if *fallback => out.note(&Note::Warn(format!(
                        "couldn't quit the {harness} session (pid {pid}): {why}; ending it instead"
                    ))),
                    Some(why) => {
                        return Err(Error::Refused(format!(
                            "refusing: couldn't quit the {harness} session (pid {pid}): {why}.\n    Nothing was torn down: look at its tab, or run yo down without --yes to be asked."
                        )));
                    }
                }
            }
            Action::Launch(spec) => {
                let l = runners.get(spec.runner).launch(sys, spec)?;
                if let (
                    Launched::Opened { tab: Some(t), .. } | Launched::Reused { tab: Some(t), .. },
                    Some(k),
                ) = (&l, &spec.record)
                {
                    // Best effort: without it, only its terminal tells
                    // whether it still has a tab.
                    let _ = ctx.ledger().set_tab(k, spec.runner, t);
                }
                out.launched(spec, &l);
            }
            Action::Focus {
                runner,
                harness,
                pid,
                tty,
                tab,
                label,
                reach,
                message,
                background,
                unattended,
                relay,
            } => {
                let mut quiet = message.as_deref().filter(|_| *background);
                // Checked again just before it's typed: it may have reached
                // a prompt since it was planned.
                if quiet.is_some()
                    && let Some(n) = crate::reach::unseen(
                        ctx,
                        harness,
                        ctx.live().iter().find(|l| l.pid == *pid),
                        label,
                        *unattended,
                    )?
                {
                    out.note(&n);
                    quiet = None;
                }
                let kind = *runner;
                let runner = runners.get(kind);
                let got = match (tty, tab, quiet) {
                    // Only its terminal will do: its tab may show something
                    // else (a hidden session), which would get the typing.
                    (Some(t), _, Some(m)) => match runner.type_line(sys, t, "", m) {
                        Typed::Yes => Focused::Yes,
                        Typed::Dry => Focused::Dry { tty: t.clone() },
                        Typed::NotFound => Focused::NotFound,
                    },
                    (None, _, Some(_)) | (None, None, None) => Focused::NotFound,
                    _ => crate::reach::focus(
                        ctx,
                        runner,
                        harness,
                        ctx.live().iter().find(|l| l.pid == *pid),
                        tty.as_deref(),
                        tab.as_deref(),
                        message.as_deref(),
                    )?,
                };
                let typed = if message.is_some() {
                    " and typed your message"
                } else {
                    ""
                };
                if let Some(m) = message
                    && matches!(got, Focused::Yes | Focused::NoClient { .. })
                {
                    let live = ctx.live().into_iter().find(|l| l.pid == *pid);
                    let to = recipient(ctx, label, |r| {
                        live.as_ref().is_some_and(|l| r.id() == Some(l.id.as_str()))
                    });
                    crate::events::delivered(ctx, &to, Via::Typed, m);
                }
                match got {
                    Focused::Yes if quiet.is_some() => out.note(&Note::Info(format!(
                        "{label} is running (pid {pid}): typed your message into its tab, without bringing it forward"
                    ))),
                    Focused::Yes => out.note(&Note::Info(format!(
                        "{label} is running (pid {pid}): brought its tab forward{typed}"
                    ))),
                    Focused::TabOnly => {
                        out.note(&Note::Info(format!(
                            "{label} is running (pid {pid}): brought its tab forward, which is showing something else ({})",
                            kind.hidden_view()
                        )));
                        out.note(&Note::Detail(if message.is_some() {
                            "switch it to the chat; your message was not typed".to_string()
                        } else {
                            "switch it to the chat".to_string()
                        }));
                    }
                    Focused::NoClient { attach } => {
                        out.note(&Note::Info(format!(
                            "{label} is running (pid {pid}): selected its {} window{typed}, but no client is attached to show it",
                            kind.name()
                        )));
                        out.note(&Note::Detail(format!("see it with: {attach}")));
                    }
                    Focused::Dry { tty } if quiet.is_some() => out.note(&Note::Info(format!(
                        "dry type: {tty}, without bringing it forward: {}",
                        quiet.unwrap_or_default()
                    ))),
                    Focused::Dry { tty } => out.note(&Note::Info(format!(
                        "dry focus: {tty}{}",
                        message
                            .as_deref()
                            .map(|m| format!(", then type: {m}"))
                            .unwrap_or_default()
                    ))),
                    Focused::NotFound => {
                        if let (Some(to), Some(m)) = (relay, message.as_deref()) {
                            out.note(&Note::Info(format!(
                                "{label} is running (pid {pid}), but not in any {} tab yo can find, so yo relays your message;",
                                kind.name()
                            )));
                            relay_one(ctx, runners, harness, to, m, out)?;
                            continue;
                        }
                        let lost = if message.is_some() {
                            " (your message was not delivered)"
                        } else {
                            ""
                        };
                        match reach {
                            Some(r) => {
                                out.note(&Note::Info(format!(
                                    "{label} is running (pid {pid}), but not in any {} tab yo can find;",
                                    kind.name()
                                )));
                                out.note(&Note::Detail(format!("reach it {r}{lost};")));
                                out.note(&Note::Detail(format!(
                                    "or end it (kill -HUP {pid}) and yo resume it"
                                )));
                            }
                            None => {
                                out.note(&Note::Info(format!(
                                    "{label} is running (pid {pid}), but not in any {} tab yo can find{lost};",
                                    kind.name()
                                )));
                                out.note(&Note::Detail(format!(
                                    "end it (kill -HUP {pid}) and yo resume it"
                                )));
                            }
                        }
                    }
                }
            }
            Action::StartBackground {
                harness,
                label,
                dir,
                call,
                record,
                woke,
            } => crate::background::start(
                ctx,
                runners,
                &crate::background::Start {
                    harness,
                    label,
                    dir,
                    call,
                    record,
                    woke: *woke,
                },
                out,
            )?,
            Action::StopBackground {
                harness,
                label,
                call,
                detached,
            } => crate::background::stop(ctx, runners, harness, label, call, *detached, out)?,
            Action::SendBackground {
                harness,
                label,
                bg,
                command,
                message,
            } => crate::background::send(
                ctx,
                runners,
                &crate::background::Send {
                    harness,
                    label,
                    bg,
                    command,
                    message,
                },
                out,
            )?,
            Action::TakeOver {
                harness,
                bg,
                label,
                tab,
                launch,
                message,
                background,
                unattended,
                relay,
            } => {
                let t = crate::background::TakeOver {
                    harness,
                    bg,
                    label,
                    tab: tab.as_deref(),
                    launch,
                    message: message.as_deref(),
                    background: *background,
                    unattended: *unattended,
                };
                if crate::background::take_over(ctx, runners, &t, out)?
                    == crate::background::Took::NoTab
                {
                    // Asked not to bring anything forward, and there's no
                    // tab to type into without it: the relay, as another
                    // session's message.
                    match (relay, message) {
                        (Some(to), Some(m)) => {
                            out.note(&Note::Info(format!(
                                "{label} is running in the background, with no tab taking it over, so yo relays your message;"
                            )));
                            relay_one(ctx, runners, harness, to, m, out)?;
                        }
                        _ => {
                            return Err(Error::Refused(format!(
                                "{label} runs in the background with no tab taking it over, and yo can't relay to it: your message was not delivered (yo {label} 'text' takes it over and types it)"
                            )));
                        }
                    }
                }
            }
            Action::Relay {
                harness,
                label,
                to,
                message,
            } => {
                out.note(&Note::Info(format!(
                    "{label}: sending your message through the relay;"
                )));
                relay_one(ctx, runners, harness, to, message, out)?;
            }
        }
    }
    Ok(())
}

/// Sends `message` to `harness`'s session named `to` through its relay,
/// saying it arrives as another session's message; only says it would
/// with dry runners (`YO_DRY_LAUNCH`), which touch no session. A failed
/// delivery is an error.
fn relay_one(
    ctx: &Ctx,
    runners: &Runners<'_>,
    harness: &str,
    to: &RelayTo,
    message: &str,
    out: &mut dyn Report,
) -> Result<()> {
    let RelayTo { name: to_name, .. } = to;
    let Some(relay) = ctx.harness(harness)?.relay() else {
        return Err(Error::Refused(format!(
            "{harness} has no relay; your message was not delivered to {to_name}"
        )));
    };
    if !runners.ends_sessions() {
        out.note(&Note::Detail(format!("dry relay to {to_name}: {message}")));
        return Ok(());
    }
    let how = relay
        .send(ctx, to, message)
        .map_err(|e| Error::Failed(format!("your message was not delivered to {to_name}: {e}")))?;
    crate::events::delivered(ctx, to_name, Via::Relay, message);
    out.note(&Note::Detail(format!(
        "delivered to {to_name} {how}: it reads as another session's message, not yours"
    )));
    Ok(())
}

/// The yo name of the session a message went to: its ledger record's, the
/// first `is` picks; else `label`, what the progress called it.
pub(crate) fn recipient(
    ctx: &Ctx,
    label: &str,
    is: impl Fn(&crate::ledger::Record) -> bool,
) -> String {
    ctx.ledger()
        .all()
        .into_iter()
        .find(|e| is(&e.record))
        .and_then(|e| e.record.name)
        .unwrap_or_else(|| label.to_string())
}

/// Copies each of `files` from the main clone into the worktree, saying
/// what it did with each.
fn mirror(sys: &dyn crate::sys::Sys, from: &Path, to: &Path, files: &[String]) -> Vec<Note> {
    let mut notes = Vec::new();
    for rel in files {
        let src = from.join(rel);
        let dst = to.join(rel);
        if !src.is_file() {
            notes.push(Note::Warn(format!(
                "no {rel} in {} -- skipped (servers that read it won't start)",
                from.display()
            )));
        } else if dst.exists() {
            notes.push(Note::Info(format!(
                "{rel} already in the worktree; left alone"
            )));
        } else if git::git(sys, to, &["check-ignore", "-q", rel]).is_none() {
            // These hold credentials: never where `git add -A` could stage one.
            notes.push(Note::Warn(format!(
                "{rel} is NOT gitignored in the worktree -- not copying (it could be committed)"
            )));
        } else if dst.parent().is_some_and(|d| fs::create_dir_all(d).is_err())
            || fs::copy(&src, &dst).is_err()
        {
            notes.push(Note::Warn(format!("couldn't copy {rel} into the worktree")));
        } else {
            // fs::copy keeps the mode, as `cp -p` did.
            notes.push(Note::Info(format!(
                "{rel} copied from the main clone (gitignored; goes away with the worktree)"
            )));
        }
    }
    notes
}

/// `git worktree remove` of `path`, forced when `force` (losing its work was
/// asked for). Unforced, git refuses one with uncommitted changes, which
/// keeps one that turned dirty since it was planned; but it refuses one with
/// submodules too, dirty or not. So for that one yo checks, here, right
/// before, what git would and what forcing would lose besides (its
/// submodules' changes and commits on no remote), refuses naming it, and
/// forces only when there's none.
fn remove_worktree(sys: &dyn Sys, repo: &Path, path: &Path, force: bool) -> Result<()> {
    let p = path.to_string_lossy();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    } else {
        let subs = submodules::check(sys, path);
        if subs.any {
            // Untracked files whatever config says: forcing deletes them.
            let mut lost = git::git_lines(
                sys,
                path,
                &["status", "--porcelain", "--untracked-files=normal"],
            )
            .unwrap_or_else(|| vec!["couldn't read its status".into()]);
            lost.extend(subs.work);
            if !lost.is_empty() {
                let lines: String = lost.iter().map(|l| format!("\n    {l}")).collect();
                return Err(Error::Failed(format!(
                    "{} has submodules, so removing it means forcing, and that would lose:{lines}",
                    path.display()
                )));
            }
            args.push("--force");
        }
    }
    args.push(&p);
    git::git_do(sys, repo, &args)
}
