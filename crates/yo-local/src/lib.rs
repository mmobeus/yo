//! The yo API in process, over yo-core: what `yo tui` uses with no daemon.

use std::collections::BTreeSet;

use yo_core::Ctx;
use yo_core::plan::{Action, Note, Report, execute};
use yo_core::reach::plan_focus_key;
use yo_core::runner::{LaunchSpec, Launched, Runner};
use yo_core::status::{self, Lister, SessionStatus, Status, Want};
use yo_proto::{Api, Done, Error, Filter, Listing, Pr, Session, State};

/// The yo API over this machine's ledger, harnesses and runner.
pub struct Local {
    ctx: Ctx,
    runner: Box<dyn Runner + Send>,
    lister: Lister,
}

impl Local {
    pub fn new(ctx: Ctx, runner: Box<dyn Runner + Send>) -> Local {
        Local {
            ctx,
            runner,
            lister: Lister::new(),
        }
    }
}

impl Api for Local {
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error> {
        // Every row, for the repos and harnesses there are to choose from;
        // then the core's filter.
        let want = Want {
            branches: true,
            focus: true,
            prs: true,
            ..Want::default()
        };
        let listing = self.lister.look(&self.ctx, &*self.runner, &want);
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
            repos: repos.into_iter().collect(),
            harnesses: harnesses.into_iter().collect(),
            now: self.ctx.sys.unix_now(),
        })
    }

    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        let plan = plan_focus_key(&self.ctx, key).map_err(|e| Error(e.to_string()))?;
        let mut notes = Notes::default();
        execute(&self.ctx, &plan, &*self.runner, &mut notes).map_err(|e| Error(e.to_string()))?;
        Ok(Done { notes: notes.0 })
    }
}

/// A plan's notes, as lines.
#[derive(Default)]
struct Notes(Vec<String>);

impl Report for Notes {
    fn note(&mut self, note: &Note) {
        let (Note::Info(s) | Note::Detail(s) | Note::Warn(s)) = note;
        self.0.push(s.clone());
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
