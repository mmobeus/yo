//! What each session is doing: ledger records, read against the live
//! sessions and what the runner shows. Derived, never stored.

use serde::Serialize;

use crate::Ctx;
use crate::events::EventLog;
use crate::git::current_branch;
use crate::harness::{self, LiveSession, LiveStatus};
use crate::ledger::{Entry, State, state_of, waiting};
use crate::machine::MachineId;
use crate::reach::tabless;
use crate::registry::Mode;
use crate::runner::{RunnerKind, Tabs};

/// A session's state, as `yo sessions` lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// Running, and blocked until someone answers it.
    NeedsYou,
    /// No id a while after launch: likely stopped at a prompt.
    #[serde(rename = "waiting?")]
    Stuck,
    /// Running, done with its turn.
    Idle,
    Working,
    /// Running; its harness doesn't say what it's doing.
    Running,
    Ready,
    Ended,
    Gone,
    NoId,
}

impl Status {
    /// Whether it's waiting on a person.
    pub fn needs_me(self) -> bool {
        matches!(self, Status::NeedsYou | Status::Stuck)
    }

    /// Where it sorts: lowest first.
    fn rank(self) -> u8 {
        match self {
            Status::NeedsYou | Status::Stuck => 0,
            Status::Idle => 1,
            Status::Working => 2,
            Status::Running => 3,
            Status::Ready => 4,
            Status::Ended => 5,
            Status::Gone => 6,
            Status::NoId => 7,
        }
    }
}

/// One session: its record, and what it's doing now.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    /// The ledger file's name.
    pub key: String,
    pub state: Status,
    /// What a [`Status::NeedsYou`] session waits for, as its harness says.
    pub waiting_for: Option<String>,
    /// Running, but its tab is gone.
    pub no_tab: bool,
    /// Running in a server shared with other sessions.
    pub daemon: bool,
    /// How a person deals with it there.
    #[serde(skip)]
    pub daemon_note: Option<String>,
    /// When it entered this state (unix seconds), where that's known.
    pub since: Option<i64>,
    pub pid: Option<u32>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub repo: Option<String>,
    pub profile: Option<String>,
    pub harness: String,
    pub agent: Option<String>,
    pub codename: Option<String>,
    /// The worktree's branch: only once [`add_branches`] has asked git.
    pub branch: Option<String>,
    /// The session it reports back to (`--from`).
    pub started_by: Option<String>,
    pub session_id: Option<String>,
    pub worktree: std::path::PathBuf,
    pub mode: Mode,
    pub home: bool,
    pub guest: Option<String>,
    pub brief: Option<String>,
    pub remote_control: Option<String>,
    pub machine: Option<MachineId>,
    pub runner: Option<RunnerKind>,
    /// The tab the runner last opened it in.
    pub tab: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    pub ended_at: Option<i64>,
    /// From the event log, once [`add_focus`] has read it.
    pub last_prompt: Option<String>,
    pub last_tool: Option<String>,
    pub last_tool_summary: Option<String>,
    /// Its latest event (unix seconds).
    pub last_activity: Option<i64>,
    /// Spent so far (US dollars, the harness's estimate).
    pub cost_usd: Option<f64>,
    /// How full its context is.
    pub context_pct: Option<f32>,
}

/// Which sessions to list.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Only those waiting on a person.
    pub needs_me: bool,
    pub repo: Option<String>,
    pub harness: Option<String>,
}

impl Filter {
    pub fn keeps(&self, s: &SessionStatus) -> bool {
        (!self.needs_me || s.state.needs_me())
            && self
                .repo
                .as_ref()
                .is_none_or(|r| s.repo.as_ref() == Some(r))
            && self.harness.as_ref().is_none_or(|h| &s.harness == h)
    }
}

/// Each entry's status, those waiting on a person first (the longest
/// first), then idle, working, running, ready, ended, gone and no-id, each
/// in the order given.
pub fn statuses(
    ctx: &Ctx,
    entries: &[Entry],
    live: &[LiveSession],
    shown: Option<&Tabs>,
) -> Vec<SessionStatus> {
    let now = ctx.sys.unix_now();
    let mut all: Vec<SessionStatus> = entries
        .iter()
        .map(|e| status(ctx, e, live, shown, now))
        .collect();
    all.sort_by_key(|s| {
        let waited_since = if s.state.needs_me() {
            s.since.unwrap_or(i64::MAX)
        } else {
            0
        };
        (s.state.rank(), waited_since)
    });
    all
}

/// Asks git for each session's branch.
pub fn add_branches(ctx: &Ctx, all: &mut [SessionStatus]) {
    for s in all {
        if s.worktree.is_dir() {
            s.branch = current_branch(&*ctx.sys, &s.worktree);
        }
    }
}

/// Reads each session's last prompt, last tool, latest activity and usage
/// from the event log.
pub fn add_focus(ctx: &Ctx, all: &mut [SessionStatus]) {
    let ids: Vec<(&str, &str)> = all
        .iter()
        .filter_map(|s| Some((s.harness.as_str(), s.session_id.as_deref()?)))
        .collect();
    let focus = EventLog::new(&*ctx.sys, &ctx.paths).focus(&ids);
    for s in all {
        let Some(id) = &s.session_id else { continue };
        if let Some(f) = focus.get(&(s.harness.clone(), id.clone())) {
            s.last_prompt = f.prompt.clone();
            s.last_tool = f.tool.clone();
            s.last_tool_summary = f.tool_summary.clone();
            s.last_activity = f.activity;
            s.cost_usd = f.cost_usd;
            s.context_pct = f.context_pct;
        }
    }
}

fn status(
    ctx: &Ctx,
    e: &Entry,
    live: &[LiveSession],
    shown: Option<&Tabs>,
    now: i64,
) -> SessionStatus {
    let r = &e.record;
    let ledger = state_of(r, live);
    let running = match ledger {
        State::Running { .. } => r.id().and_then(|id| live.iter().find(|l| l.id == id)),
        _ => None,
    };
    let mut waiting_for = None;
    let (state, since) = match ledger {
        State::Running { .. } => {
            let state = match running.and_then(|l| l.status.as_ref()) {
                Some(LiveStatus::Waiting(why)) => {
                    waiting_for = why.clone();
                    Status::NeedsYou
                }
                Some(LiveStatus::Idle) => Status::Idle,
                Some(LiveStatus::Working) => Status::Working,
                Some(LiveStatus::Other) | None => Status::Running,
            };
            let since = (state != Status::Running)
                .then(|| running.and_then(|l| l.status_since))
                .flatten();
            (state, since)
        }
        _ if waiting(r, ledger, now) => (Status::Stuck, r.created_at),
        State::Ready => (Status::Ready, None),
        State::Ended => (Status::Ended, r.ended_at),
        State::Gone => (Status::Gone, None),
        State::NoId => (Status::NoId, None),
    };
    let daemon_note = running.and_then(|l| l.shared.clone());
    let text = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
    SessionStatus {
        key: e.key.0.clone(),
        state,
        waiting_for,
        no_tab: tabless(ctx, r, live, shown).is_some(),
        daemon: daemon_note.is_some(),
        daemon_note,
        since,
        pid: match ledger {
            State::Running { pid } => Some(pid),
            _ => None,
        },
        name: text(&r.name),
        title: text(&r.title),
        repo: text(&r.repo),
        profile: text(&r.profile),
        harness: text(&r.harness).unwrap_or_else(|| harness::DEFAULT.to_string()),
        agent: text(&r.agent),
        codename: text(&r.codename),
        branch: None,
        started_by: text(&r.from),
        session_id: text(&r.session_id),
        worktree: r.worktree.clone(),
        mode: r.mode_or_default(),
        home: r.home,
        guest: text(&r.guest),
        brief: text(&r.brief),
        remote_control: text(&r.remote_control),
        machine: r.machine.clone(),
        runner: r.runner,
        tab: text(&r.tab),
        created_at: r.created_at,
        updated_at: r.updated_at,
        ended_at: r.ended_at,
        last_prompt: None,
        last_tool: None,
        last_tool_summary: None,
        last_activity: None,
        cost_usd: None,
        context_pct: None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::fake::{FakeSys, TempDir};
    use crate::ledger::{Key, Record};

    fn entry(name: &str, dir: &Path) -> Entry {
        Entry {
            key: Key(name.into()),
            record: Record {
                worktree: dir.to_path_buf(),
                session_id: Some(format!("s-{name}")),
                name: Some(name.into()),
                repo: Some("api".into()),
                ..Record::default()
            },
        }
    }

    fn live(name: &str, status: Option<LiveStatus>, since: Option<i64>) -> LiveSession {
        LiveSession {
            harness: "claude".into(),
            id: format!("s-{name}"),
            pid: 7,
            cwd: "/w".into(),
            name: None,
            updated_at: 0,
            status,
            status_since: since,
            shared: None,
        }
    }

    fn ctx() -> (TempDir, Ctx) {
        let t = TempDir::new().unwrap();
        fs::create_dir_all(t.path().join(".config/yo")).unwrap();
        fs::write(t.path().join(".config/yo/config.json"), "{}").unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        let ctx = Ctx::load(sys, t.path()).unwrap();
        (t, ctx)
    }

    #[test]
    fn those_waiting_on_you_come_first_the_longest_first() {
        let (t, ctx) = ctx();
        let dir = t.path();
        let mut entries: Vec<Entry> = ["ready", "work", "new", "idle", "odd", "old"]
            .iter()
            .map(|n| entry(n, dir))
            .collect();
        entries.push(entry("gone", Path::new("/nowhere")));
        let mut stuck = entry("stuck", dir);
        stuck.record.session_id = None;
        stuck.record.harness = Some("codex".into());
        stuck.record.created_at = Some(5);
        entries.push(stuck);
        let why = || Some("permission prompt".to_string());
        let live = [
            live("work", Some(LiveStatus::Working), Some(10)),
            live("new", Some(LiveStatus::Waiting(why())), Some(50)),
            live("idle", Some(LiveStatus::Idle), Some(1)),
            live("odd", Some(LiveStatus::Other), Some(1)),
            live("old", Some(LiveStatus::Waiting(None)), Some(20)),
        ];
        let got = statuses(&ctx, &entries, &live, None);
        let rows: Vec<(&str, Status, Option<i64>)> = got
            .iter()
            .map(|s| (s.name.as_deref().unwrap(), s.state, s.since))
            .collect();
        assert_eq!(
            rows,
            [
                ("stuck", Status::Stuck, Some(5)),
                ("old", Status::NeedsYou, Some(20)),
                ("new", Status::NeedsYou, Some(50)),
                ("idle", Status::Idle, Some(1)),
                ("work", Status::Working, Some(10)),
                // A status yo doesn't know: running, and since nothing.
                ("odd", Status::Running, None),
                ("ready", Status::Ready, None),
                ("gone", Status::Gone, None),
            ]
        );
        assert_eq!(got[2].waiting_for, why());
        assert_eq!(got[1].waiting_for, None);
    }

    #[test]
    fn filters() {
        let (t, ctx) = ctx();
        let mut other = entry("b", t.path());
        other.record.repo = Some("web".into());
        other.record.harness = Some("codex".into());
        // Codex with no id long after launch: `waiting?`.
        let mut stuck = entry("c", t.path());
        stuck.record.session_id = None;
        stuck.record.harness = Some("codex".into());
        stuck.record.created_at = Some(5);
        let entries = [entry("a", t.path()), other, stuck];
        let live = [live("a", Some(LiveStatus::Waiting(None)), None)];
        let all = statuses(&ctx, &entries, &live, None);
        let names = |f: Filter| -> Vec<String> {
            all.iter()
                .filter(|s| f.keeps(s))
                .filter_map(|s| s.name.clone())
                .collect()
        };
        assert_eq!(names(Filter::default()), ["c", "a", "b"]);
        let needs_me = Filter {
            needs_me: true,
            ..Filter::default()
        };
        assert_eq!(names(needs_me), ["c", "a"]);
        let repo = Filter {
            repo: Some("web".into()),
            ..Filter::default()
        };
        assert_eq!(names(repo), ["b"]);
        let codex = Filter {
            harness: Some("codex".into()),
            ..Filter::default()
        };
        assert_eq!(names(codex), ["c", "b"]);
        // A record naming no harness is Claude's.
        let claude = Filter {
            harness: Some("claude".into()),
            ..Filter::default()
        };
        assert_eq!(names(claude), ["a"]);
    }
}
