//! The yo API in process, over yo-core: what `yo tui` uses with no daemon.

use std::collections::BTreeSet;
use std::path::PathBuf;

use yo_core::Ctx;
use yo_core::create::{CreateRequest, plan_create, unplaced};
use yo_core::down::{
    Children, DownOpts, Found, children_lines, describe, plan_down_children_of, plan_down_named,
};
use yo_core::ledger::{Entry, state_of};
use yo_core::plan::{Action, Note, Plan, Report, execute};
use yo_core::reach::{
    ResumeOpts, check_resume, ensure_guest, entry, plan_focus_key, plan_reach, plan_resume,
};
use yo_core::runner::{LaunchSpec, Launched, Runners, Shown};
use yo_core::status::{self, Lister, SessionStatus, Status, Want};
use yo_core::sweep::{self, SweepOpts, plan_sweep};
use yo_proto::{
    Api, Done, Down, Error, Filter, History, Listing, Message, MessageFilter, Pr, Preview, Said,
    Session, Start, StartOptions, State, Sweep, Verdict, Worktree,
};

/// The yo API over this machine's ledger, harnesses and runner.
pub struct Local {
    ctx: Ctx,
    runners: Runners<'static>,
    lister: Lister,
    /// Where it was started: sweep never removes the worktree it's in.
    cwd: PathBuf,
    /// No person watches what it does ([`Local::unattended`]).
    unattended: bool,
}

impl Local {
    pub fn new(ctx: Ctx, runners: Runners<'static>, cwd: PathBuf) -> Local {
        Local {
            ctx,
            runners,
            lister: Lister::new(),
            cwd,
            unattended: false,
        }
    }

    /// For a caller with no person watching (`yo mcp`, a model's tool
    /// call): [`Api::send`] refuses to type into a session yo can't tell
    /// isn't waiting on a prompt, rather than typing with its tab brought
    /// forward, since nobody is there to see it.
    pub fn unattended(mut self) -> Local {
        self.unattended = true;
        self
    }

    /// `plan`, run, and what it said.
    fn run(&self, plan: &Plan) -> Result<Vec<String>, Error> {
        let mut notes = Notes::default();
        execute(&self.ctx, plan, &self.runners, &mut notes).map_err(err)?;
        Ok(notes.0)
    }

    /// The session `key` names, with its guest repo registered again if
    /// that's gone (as `yo NAME` and `yo resume` do), and what that said.
    fn reachable(&mut self, key: &str) -> Result<(Entry, Vec<String>), Error> {
        let e = entry(&self.ctx, key).map_err(err)?;
        let notes = ensure_guest(&mut self.ctx, &e).map_err(err)?;
        Ok((e, notes.iter().map(words).collect()))
    }

    /// `yo down NAME --yes`'s plan, before anything's asked.
    fn plan_down(&self, d: &Down) -> Result<Planned, Error> {
        let e = entry(&self.ctx, &d.key).map_err(err)?;
        let name = name(&e);
        if d.children {
            // A name or an id: whichever it goes by.
            let who = e
                .record
                .name
                .clone()
                .or_else(|| e.record.id().map(str::to_string))
                .unwrap_or_else(|| e.key.0.clone());
            let only = d.only.as_deref();
            let c =
                plan_down_children_of(&self.ctx, &self.runners, &who, YES, only).map_err(err)?;
            Ok(Planned::Children(name, c))
        } else {
            let (other, plan) = plan_down_named(&self.ctx, &self.runners, &e, YES).map_err(err)?;
            Ok(Planned::One(Box::new(other), plan))
        }
    }

    /// Records live sessions the ledger hasn't, so one yo didn't start
    /// holds its worktree through the ledger too (as `yo sweep` does).
    fn sync(&self) {
        let _ = self
            .ctx
            .sync_live(&self.ctx.live(), &self.runners, &Default::default());
    }
}

/// How the yo API plans a teardown: as `--yes` does, since the person has
/// said yes to the preview already, so what `--yes` refuses is refused
/// here too. Uncommitted work is never lost from here.
const YES: DownOpts = DownOpts {
    yes: true,
    discard: false,
};

enum Planned {
    One(Box<yo_core::down::Other>, Plan),
    Children(String, Children),
}

fn err(e: yo_core::Error) -> Error {
    Error(e.to_string())
}

fn words(n: &Note) -> String {
    let (Note::Info(s) | Note::Detail(s) | Note::Warn(s)) = n;
    s.clone()
}

fn name(e: &Entry) -> String {
    e.record.name.clone().unwrap_or_else(|| e.key.0.clone())
}

impl Api for Local {
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error> {
        // Every row, for the repos and harnesses there are to choose from;
        // then the core's filter.
        let want = Want {
            from: filter.from.clone(),
            branches: true,
            focus: true,
            prs: true,
            ..Want::default()
        };
        let listing = self.lister.look(&self.ctx, &self.runners, &want);
        let repos: BTreeSet<String> = listing.rows.iter().filter_map(|s| s.repo.clone()).collect();
        let harnesses: BTreeSet<String> = listing.rows.iter().map(|s| s.harness.clone()).collect();
        let keep = status::Filter {
            needs_me: filter.needs_me,
            repo: filter.repo.clone(),
            harness: filter.harness.clone(),
        };
        Ok(Listing {
            rows: listing
                .rows
                .iter()
                .filter(|s| keep.keeps(s))
                .map(session)
                .collect(),
            records: listing.records,
            needs_you: listing.rows.iter().filter(|s| s.state.needs_me()).count(),
            repos: repos.into_iter().collect(),
            harnesses: harnesses.into_iter().collect(),
            now: self.ctx.sys.unix_now(),
            notify: yo_core::events::notifies(&*self.ctx.sys, &self.ctx.paths),
        })
    }

    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        let plan = plan_focus_key(&self.ctx, key).map_err(err)?;
        Ok(Done {
            notes: self.run(&plan)?,
        })
    }

    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error> {
        if text.trim().is_empty() {
            return Err(Error("nothing to send".into()));
        }
        let (e, mut notes) = self.reachable(key)?;
        let st = state_of(&e.record, &self.ctx.live());
        let o = ResumeOpts {
            message: Some(text.to_string()),
            background: true,
            unattended: self.unattended,
            ..ResumeOpts::default()
        };
        let plan = plan_reach(&self.ctx, &e, st, &name(&e), &o).map_err(err)?;
        notes.extend(self.run(&plan)?);
        Ok(Done { notes })
    }

    fn resume(&mut self, key: &str) -> Result<Done, Error> {
        let e = entry(&self.ctx, key).map_err(err)?;
        let live = self.ctx.live();
        let shown = || {
            if live.is_empty() {
                Shown::default()
            } else {
                self.runners.shown(&*self.ctx.sys)
            }
        };
        check_resume(&self.ctx, &e, &live, shown).map_err(err)?;
        let (e, mut notes) = self.reachable(key)?;
        let plan = plan_resume(&self.ctx, &e, &ResumeOpts::default()).map_err(err)?;
        notes.extend(self.run(&plan)?);
        Ok(Done { notes })
    }

    fn down_preview(&mut self, d: &Down) -> Result<Preview, Error> {
        match self.plan_down(d)? {
            Planned::One(other, plan) => {
                let mut lines = vec![format!("Tearing down {} would:", other.name)];
                lines.extend(describe(&other, &plan));
                Ok(Preview {
                    lines,
                    go: true,
                    keys: vec![other.key.0.clone()],
                })
            }
            Planned::Children(name, c) => {
                if c.go.is_empty() && c.skipped.is_empty() {
                    return Ok(Preview {
                        lines: vec![format!(
                            "no sessions in the ledger were started from {name}."
                        )],
                        go: false,
                        keys: Vec::new(),
                    });
                }
                let mut lines = children_lines(&c, true);
                while lines.last().is_some_and(String::is_empty) {
                    lines.pop();
                }
                if c.go.is_empty() {
                    lines.push("nothing to tear down.".into());
                }
                Ok(Preview {
                    lines,
                    go: !c.go.is_empty(),
                    keys: c.go.iter().map(|(o, _)| o.key.0.clone()).collect(),
                })
            }
        }
    }

    fn down(&mut self, d: &Down) -> Result<Done, Error> {
        match self.plan_down(d)? {
            Planned::One(other, plan) => {
                let mut notes = self.run(&plan)?;
                if let Found::Worktree { branch, .. } = &other.found {
                    notes.push(format!("worktree removed; branch '{branch}' kept."));
                }
                notes.push(format!("{} torn down.", other.name));
                Ok(Done { notes })
            }
            Planned::Children(name, Children { go, skipped }) => {
                if go.is_empty() {
                    return Err(Error(format!(
                        "nothing to tear down among {name}'s sessions"
                    )));
                }
                // One that fails doesn't stop the rest.
                let (mut done, mut failed, mut notes) = (Vec::new(), Vec::new(), Vec::new());
                for (other, plan) in &go {
                    match self.run(plan) {
                        Ok(n) => {
                            notes.extend(n);
                            done.push(other.name.clone());
                        }
                        Err(e) => failed.push(format!("{} ({e})", other.name)),
                    }
                }
                if !done.is_empty() {
                    notes.push(format!("torn down: {}.", done.join(", ")));
                }
                if !failed.is_empty() {
                    notes.push(format!("not torn down: {}.", failed.join(", ")));
                }
                let left: Vec<&str> = skipped.iter().map(|s| s.name.as_str()).collect();
                if !left.is_empty() {
                    notes.push(format!("skipped: {}.", left.join(", ")));
                }
                Ok(Done { notes })
            }
        }
    }

    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        self.sync();
        // Every verdict, for the person to choose among; nothing's removed.
        let o = SweepOpts {
            include_stale: true,
            include_suspended: true,
            ..SweepOpts::default()
        };
        let (reports, notes, _) = plan_sweep(&self.ctx, &self.cwd, &o).map_err(err)?;
        let mut out = Sweep {
            rows: Vec::new(),
            notes: notes.iter().map(words).collect(),
        };
        for r in reports {
            if r.missing {
                let at = self
                    .ctx
                    .registry
                    .repo(&r.key)
                    .map(|x| x.path.display().to_string());
                out.notes.push(format!(
                    "{}: no clone at {} — skipped",
                    r.key,
                    at.unwrap_or_default()
                ));
                continue;
            }
            out.rows.extend(r.rows.into_iter().map(|row| Worktree {
                repo: r.key.clone(),
                path: row.worktree.path.display().to_string(),
                branch: row.worktree.branch.filter(|_| !row.worktree.detached),
                verdict: match row.verdict {
                    sweep::Verdict::Dead => Verdict::Dead,
                    sweep::Verdict::Stale => Verdict::Stale,
                    sweep::Verdict::Suspended => Verdict::Suspended,
                    sweep::Verdict::Keep => Verdict::Keep,
                },
                why: row.why,
            }));
        }
        Ok(out)
    }

    fn sweep(&mut self, paths: &[String]) -> Result<Done, Error> {
        if paths.is_empty() {
            return Err(Error("no worktrees chosen".into()));
        }
        self.sync();
        let o = SweepOpts {
            only: Some(paths.iter().map(PathBuf::from).collect()),
            ..SweepOpts::default()
        };
        let (_, _, plan) = plan_sweep(&self.ctx, &self.cwd, &o).map_err(err)?;
        let going = plan
            .actions
            .iter()
            .filter(|a| matches!(a, Action::SweepWorktree { .. }))
            .count();
        let mut notes = self.run(&plan)?;
        if going < paths.len() {
            notes.push(format!(
                "{} of {} chosen kept: no longer removable",
                paths.len() - going,
                paths.len()
            ));
        }
        Ok(Done { notes })
    }

    fn start_options(&mut self) -> Result<StartOptions, Error> {
        let reg = &self.ctx.registry;
        let default = &reg.defaults.harness;
        let mut harnesses: Vec<String> = self
            .ctx
            .harnesses
            .iter()
            .map(|h| h.name().to_string())
            .collect();
        harnesses.sort_by_key(|h| h != default);
        Ok(StartOptions {
            repos: reg.repos().iter().map(|r| r.key.clone()).collect(),
            profiles: reg.profiles().iter().map(|p| p.name.clone()).collect(),
            harnesses,
            default_repo: reg.default_repo().map(|r| r.key.clone()),
        })
    }

    fn start(&mut self, s: &Start) -> Result<Done, Error> {
        if s.brief.trim().is_empty() {
            return Err(Error("no brief: nothing started".into()));
        }
        let given = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        // `yo [flags] INPUT 'brief'`, `-` for an unnamed one. It always
        // creates, as `yo` with a flag does, rather than reaching a session
        // of that name.
        let input = given(&s.input).unwrap_or_else(|| "-".into());
        // `yo` reads a first argument that's a repo's or a profile's name as
        // that repo or profile, which would take the form's place and make
        // the brief the name: refused, rather than read that way.
        let reg = &self.ctx.registry;
        if reg.repo(&input).is_some() || reg.profile(&input).is_some() {
            return Err(Error(format!(
                "'{input}' is a repo's or profile's name: name the session something else"
            )));
        }
        let req = CreateRequest {
            cwd: self.cwd.clone(),
            repo: given(&s.repo),
            profile: given(&s.profile),
            harness: given(&s.harness),
            model: given(&s.model),
            title: given(&s.title),
            background: s.background,
            from: given(&s.from),
            args: vec![input.clone(), s.brief.clone()],
            ..CreateRequest::default()
        };
        // The CLI asks on the terminal where an unregistered repo goes, and
        // the TUI owns this one: placing it (a clone, maybe) is left to a
        // shell, where that's asked.
        if let Some(owner_repo) = unplaced(&self.ctx, &req).map_err(err)? {
            return Err(Error(format!(
                "{owner_repo} isn't registered: start it once from a shell (yo {input}), where yo asks where it goes"
            )));
        }
        let plan = plan_create(&self.ctx, &req).map_err(err)?;
        let started = plan.actions.iter().find_map(|a| match a {
            Action::PutRecord(e) => Some(name(e)),
            _ => None,
        });
        let mut notes = self.run(&plan)?;
        if let Some(n) = started {
            notes.push(format!("started {n}."));
        }
        Ok(Done { notes })
    }

    fn messages(&mut self, select: &MessageFilter) -> Result<Vec<Message>, Error> {
        // As `yo messages` does: the ids harnesses reported since, first,
        // so a session is found by them.
        self.ctx.learn_ids();
        let sel = yo_core::messages::Select {
            session: select.session.clone(),
            from: select.from.clone(),
        };
        Ok(yo_core::messages::list(&self.ctx, &sel)
            .into_iter()
            .map(message)
            .collect())
    }

    fn history(&mut self, key: &str) -> Result<History, Error> {
        self.ctx.learn_ids();
        let e = entry(&self.ctx, key).map_err(err)?;
        let h = yo_core::history::of(&self.ctx, &e);
        let said = h
            .said
            .into_iter()
            .map(|s| match s {
                yo_core::history::Said::Prompt { ts, text, brief } => Said {
                    ts,
                    what: if brief { "brief" } else { "prompt" }.into(),
                    text,
                    message: None,
                },
                yo_core::history::Said::Message(m) => Said {
                    ts: m.ts,
                    what: "message".into(),
                    text: m.text.clone(),
                    message: Some(message(m)),
                },
            })
            .collect();
        Ok(History {
            said,
            prompts: h.prompts,
        })
    }
}

/// A message, as the API gives it.
fn message(m: yo_core::messages::Message) -> Message {
    Message {
        ts: m.ts,
        from: m.from,
        to: m.to,
        via: m.via.name().to_string(),
        state: m.state.name().to_string(),
        text: m.text,
    }
}

/// A plan's notes, as lines.
#[derive(Default)]
struct Notes(Vec<String>);

impl Report for Notes {
    fn note(&mut self, note: &Note) {
        self.0.push(words(note));
    }
    fn doing(&mut self, _: &Action) {}
    fn launched(&mut self, _: &LaunchSpec, _: &Launched) {}
}

fn session(s: &SessionStatus) -> Session {
    Session {
        key: s.key.clone(),
        state: match s.state {
            Status::NeedsYou => State::NeedsYou,
            Status::Stuck => State::Stuck,
            Status::Idle => State::Idle,
            Status::Working => State::Working,
            Status::Running => State::Running,
            Status::Ready => State::Ready,
            Status::Ended => State::Ended,
            Status::Gone => State::Gone,
            Status::NoId => State::NoId,
        },
        state_words: s.state_words(),
        since: s.since,
        name: s.name.clone(),
        title: s.title.clone(),
        brief: s.brief.clone(),
        repo: s.repo.clone(),
        profile: s.profile.clone(),
        harness: s.harness.clone(),
        runner: s.runner_label(),
        branch: s.branch.clone(),
        pr: s.pr.as_ref().map(|p| Pr {
            number: p.number,
            state: p.state.to_lowercase(),
        }),
        last_prompt: s.last_prompt.clone(),
        last_tool: s.last_tool.clone(),
        last_tool_summary: s.last_tool_summary.clone(),
        last_activity: s.last_activity,
        cost_usd: s.cost_usd,
        context_pct: s.context_pct,
        worktree: s.worktree.display().to_string(),
        started_by: s.started_by.clone(),
    }
}

#[cfg(test)]
mod tests;
