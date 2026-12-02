//! What each session is doing: ledger records, read against the live
//! sessions and what the runner shows. Derived, never stored.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::Ctx;
use crate::events::{EventLog, NeedsInput, TEXT, WORD, clean};
use crate::git::current_branch;
use crate::github::{Pr, pr_index};
use crate::harness::{self, LiveSession, LiveStatus};
use crate::ledger::{Adopted, Entry, State, state_of, waiting};
use crate::machine::MachineId;
use crate::reach::tabless;
use crate::registry::Mode;
use crate::runner::{RunnerKind, Runners, Shown};
use crate::session::started_from;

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
    /// Its harness runs it in the background (its background id): `runner`
    /// and `tab` are where it was last taken over.
    pub background: Option<String>,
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
    /// Its branch's PR: only once a [`Lister`] has asked gh ([`Want::prs`]).
    /// Not in `-o json`, which doesn't ask.
    #[serde(skip)]
    pub pr: Option<Pr>,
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
    /// From the harness's own report (Codex's rollout), or the event log
    /// once [`add_focus`] has read it.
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

/// What a listing reads: which records, which rows of them, and whether
/// to ask git and the event log (each only when what's shown needs it).
#[derive(Clone, Debug, Default)]
pub struct Want {
    /// Only the sessions this one started (`--from`).
    pub from: Option<String>,
    pub filter: Filter,
    /// Each row's branch, from git.
    pub branches: bool,
    /// Each row's last prompt, tool, activity and usage, from the event log.
    pub focus: bool,
    /// Each row's PR, from gh (and its branch, from git): one listing per
    /// repo, asked again at most every [`PRS_EVERY`] seconds.
    pub prs: bool,
}

/// One look at the sessions.
#[derive(Debug, Default)]
pub struct Listing {
    /// The rows [`Want`] keeps, ordered as [`statuses`] orders them.
    pub rows: Vec<SessionStatus>,
    /// How many records there were before the filter: none, and the
    /// ledger (or `--from`) has nothing to list.
    pub records: usize,
    /// The live sessions this look recorded, for the caller to say so or not.
    pub adopted: Vec<Adopted>,
}

/// Every how many looks the runner is asked for its tabs again, which takes
/// longer than the rest; also asked when what's running changes.
const TABS_EVERY: u32 = 5;

/// How long a repo's PR listing is kept (seconds): gh goes over the
/// network.
pub const PRS_EVERY: i64 = 60;

/// Gathers the sessions' rows, look after look, for `yo sessions` (one
/// look), `--watch` and the TUI (many): learns the ids harnesses have
/// reported, records live sessions the ledger hasn't, and keeps the
/// runner's tabs between looks.
#[derive(Debug, Default)]
pub struct Lister {
    looks: u32,
    tabs: Shown,
    pids: Vec<u32>,
    /// Each GitHub repo's PRs by branch (`None`: gh couldn't list them),
    /// and when they were asked for.
    prs: BTreeMap<String, (i64, Option<BTreeMap<String, Pr>>)>,
}

impl Lister {
    pub fn new() -> Lister {
        Lister::default()
    }

    /// Looks again. A ledger that can't be written doesn't stop it.
    pub fn look(&mut self, ctx: &Ctx, runners: &Runners<'_>, want: &Want) -> Listing {
        ctx.learn_ids();
        let live = ctx.live();
        let asked = std::cell::OnceCell::new();
        let adopted = ctx.sync_live(&live, runners, &asked).unwrap_or_default();
        if self.looks == 0 {
            // Old days go even when no hook has run since.
            EventLog::new(&*ctx.sys, &ctx.paths).prune();
        }
        let pids: Vec<u32> = live.iter().map(|l| l.pid).collect();
        if self.looks.is_multiple_of(TABS_EVERY) || pids != self.pids {
            // Not asked when nothing runs.
            self.tabs = if live.is_empty() {
                Shown::default()
            } else {
                // Asked already, for a session it recorded.
                asked
                    .into_inner()
                    .unwrap_or_else(|| runners.shown(&*ctx.sys))
            };
            self.pids = pids;
        }
        self.looks = self.looks.wrapping_add(1);
        let entries = match &want.from {
            Some(f) => started_from(ctx, f),
            None => ctx.ledger().all(),
        };
        let mut rows = statuses(ctx, &entries, &live, &self.tabs);
        rows.retain(|s| want.filter.keeps(s));
        if want.branches || want.prs {
            add_branches(ctx, &mut rows);
        }
        if want.prs {
            self.add_prs(ctx, &mut rows);
        }
        if want.focus {
            add_focus(ctx, &mut rows);
        }
        Listing {
            rows,
            records: entries.len(),
            adopted,
        }
    }
}

impl Lister {
    /// Each row's PR, by its repo's GitHub name and its branch.
    fn add_prs(&mut self, ctx: &Ctx, rows: &mut [SessionStatus]) {
        let now = ctx.sys.unix_now();
        for s in rows {
            let (Some(key), Some(branch)) = (&s.repo, &s.branch) else {
                continue;
            };
            let Some(gh) = ctx
                .registry
                .repo(key)
                .and_then(|r| ctx.registry.github_for(&*ctx.sys, r))
            else {
                continue;
            };
            let fresh = self
                .prs
                .get(&gh)
                .is_some_and(|(at, _)| now - at < PRS_EVERY);
            if !fresh {
                let idx = pr_index(&*ctx.sys, &gh);
                self.prs.insert(gh.clone(), (now, idx));
            }
            s.pr = self
                .prs
                .get(&gh)
                .and_then(|(_, idx)| idx.as_ref()?.get(branch).cloned());
        }
    }
}

impl SessionStatus {
    /// Where it runs, as `yo sessions -o wide` and the yo API say it: its
    /// runner (a record naming none is iTerm's), or `bg` for a background
    /// session, whatever runner it's taken over in.
    pub fn runner_label(&self) -> String {
        match &self.background {
            Some(_) => "bg".to_string(),
            None => self.runner.unwrap_or_default().as_str().to_string(),
        }
    }

    /// The state as `yo sessions` and `yo tui` say it: the state, what it
    /// waits for, and where it is.
    pub fn state_words(&self) -> String {
        let mut w = match self.state {
            Status::NeedsYou => "needs you",
            Status::Stuck => "waiting?",
            Status::Idle => "idle",
            Status::Working => "working",
            Status::Running => "running",
            Status::Ready => "ready",
            Status::Ended => "ended",
            Status::Gone => "gone",
            Status::NoId => "no-id",
        }
        .to_string();
        if let Some(why) = &self.waiting_for {
            let why = match why.as_str() {
                "permission prompt" => "permission",
                "input needed" => "input",
                other => other,
            };
            w.push_str(": ");
            w.push_str(why);
        }
        if self.no_tab {
            w.push_str(" (no tab)");
        } else if self.daemon {
            w.push_str(" (daemon)");
        } else if self.background.is_some() && self.pid.is_some() {
            w.push_str(" (background)");
        }
        w
    }
}

/// Each entry's status, those waiting on a person first (the longest
/// first), then idle, working, running, ready, ended, gone and no-id, each
/// in the order given.
pub fn statuses(
    ctx: &Ctx,
    entries: &[Entry],
    live: &[LiveSession],
    shown: &Shown,
) -> Vec<SessionStatus> {
    let now = ctx.sys.unix_now();
    let mut all: Vec<SessionStatus> = entries
        .iter()
        .map(|e| status(ctx, e, live, shown, now))
        .collect();
    add_needs(ctx, &mut all, live);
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

/// For a working session whose harness doesn't say when it waits on a
/// person (Codex): needs you, when its hook logged that it asked for one
/// after the session last wrote anything. An answer either way has the
/// harness write again, which clears it. The log is read only when there's
/// such a session. A day file yo can't read hides only what was logged
/// there: a prompt logged on any other day still counts.
fn add_needs(ctx: &Ctx, all: &mut [SessionStatus], live: &[LiveSession]) {
    let harnesses = harness::all();
    let says = |name: &str| {
        harnesses
            .iter()
            .find(|h| h.name() == name)
            .is_none_or(|h| h.capabilities().says_waiting)
    };
    let ask: Vec<(&str, &str)> = all
        .iter()
        .filter(|s| s.state == Status::Working && !says(&s.harness))
        .filter_map(|s| Some((s.harness.as_str(), s.session_id.as_deref()?)))
        .collect();
    if ask.is_empty() {
        return;
    }
    let needs = EventLog::new(&*ctx.sys, &ctx.paths).needs_input(&ask);
    for s in all {
        if s.state != Status::Working {
            continue;
        }
        let Some(id) = &s.session_id else { continue };
        let Some(l) = live.iter().find(|l| l.harness == s.harness && &l.id == id) else {
            continue;
        };
        if let Some((ts, why)) = asked(&needs, l) {
            s.state = Status::NeedsYou;
            s.waiting_for = why;
            s.since = Some(ts.div_euclid(1000));
        }
    }
}

/// For a running session `l` whose harness doesn't say when it waits on a
/// person: when (unix ms) its hook logged that it asked for one, and why,
/// if it did after `l` last wrote anything (an answer has it write again).
/// `needs` is [`EventLog::needs_input`]'s.
///
/// The one rule for a hook's log, here and for a background send
/// ([`crate::reach`]): a prompt logged counts whatever state yo's hooks are
/// in now (they logged it). Only a background send asks whether no prompt
/// logged means none was asked, which needs yo's hooks current and
/// approved.
pub(crate) fn asked(needs: &NeedsInput, l: &LiveSession) -> Option<(i64, Option<String>)> {
    let (ts, why) = needs.asked.get(&(l.harness.clone(), l.id.clone()))?;
    (*ts > l.updated_at).then(|| (*ts, Some(why.replace('_', " ")).filter(|w| !w.is_empty())))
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
/// from the event log, where the harness's own report hasn't said them.
pub fn add_focus(ctx: &Ctx, all: &mut [SessionStatus]) {
    let ids: Vec<(&str, &str)> = all
        .iter()
        .filter_map(|s| Some((s.harness.as_str(), s.session_id.as_deref()?)))
        .collect();
    let focus = EventLog::new(&*ctx.sys, &ctx.paths).focus(&ids);
    for s in all {
        let Some(id) = &s.session_id else { continue };
        if let Some(f) = focus.get(&(s.harness.clone(), id.clone())) {
            // A harness's own report, where it has one, says it alone.
            if s.last_tool.is_none() {
                s.last_tool = f.tool.clone();
                s.last_tool_summary = f.tool_summary.clone();
            }
            s.last_prompt = s.last_prompt.take().or_else(|| f.prompt.clone());
            s.last_activity = s.last_activity.max(f.activity);
            s.cost_usd = f.cost_usd;
            // The harness's own report, where it has one, is the latest.
            s.context_pct = s.context_pct.or(f.context_pct);
        }
    }
}

fn status(ctx: &Ctx, e: &Entry, live: &[LiveSession], shown: &Shown, now: i64) -> SessionStatus {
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
    // The harness's own report of its last prompt and tool (Codex's
    // rollout), cleaned as the event log's are, and with no text when the
    // config says to keep none.
    let focus = running.map(|l| l.focus.clone()).unwrap_or_default();
    let some = |s: &str, max| Some(clean(s, max)).filter(|s| !s.is_empty());
    let text_of = |v: &Option<String>| {
        v.as_deref()
            .filter(|_| ctx.registry.defaults.event_text)
            .and_then(|s| some(s, TEXT))
    };
    let text = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
    SessionStatus {
        key: e.key.0.clone(),
        state,
        waiting_for,
        no_tab: tabless(ctx, r, live, shown).is_some(),
        daemon: daemon_note.is_some(),
        daemon_note,
        background: r.background().map(str::to_string),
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
        pr: None,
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
        last_prompt: text_of(&focus.prompt),
        last_tool: focus.tool.as_deref().and_then(|t| some(t, WORD)),
        last_tool_summary: text_of(&focus.tool_summary),
        last_activity: focus.activity,
        cost_usd: None,
        context_pct: running.and_then(|l| l.context_pct),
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
    use crate::runner::{Runner, Tabs};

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
            background: None,
            context_pct: None,
            focus: Default::default(),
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
        let got = statuses(&ctx, &entries, &live, &Shown::default());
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
    fn a_harness_that_cant_say_needs_you_from_its_hook_until_it_writes_again() {
        use crate::events::{Event, EventKind, EventLog};
        let (t, ctx) = ctx();
        let codex = |name: &str| {
            let mut e = entry(name, t.path());
            e.record.harness = Some("codex".into());
            e
        };
        let working = |name: &str, harness: &str, wrote_ms: i64| LiveSession {
            harness: harness.into(),
            updated_at: wrote_ms,
            context_pct: Some(25.0),
            ..live(name, Some(LiveStatus::Working), Some(10))
        };
        let log = EventLog::new(&*ctx.sys, &ctx.paths);
        for (session, harness, ts) in [
            ("s-asked", "codex", 5000),
            ("s-answered", "codex", 5000),
            ("s-claude", "claude", 5000),
        ] {
            log.append(&Event {
                v: 1,
                ts,
                machine: MachineId("m".into()),
                harness: Some(harness.into()),
                session: Some(session.into()),
                key: None,
                kind: EventKind::NeedsInput {
                    why: "permission_prompt".into(),
                },
            })
            .unwrap();
        }
        let entries = [codex("asked"), codex("answered"), entry("claude", t.path())];
        let live = [
            working("asked", "codex", 4000),
            // Wrote again after the prompt: answered.
            working("answered", "codex", 6000),
            // Claude says for itself.
            working("claude", "claude", 4000),
        ];
        let got = statuses(&ctx, &entries, &live, &Shown::default());
        let rows: Vec<(&str, Status, Option<i64>, Option<&str>)> = got
            .iter()
            .map(|s| {
                (
                    s.name.as_deref().unwrap(),
                    s.state,
                    s.since,
                    s.waiting_for.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "asked",
                    Status::NeedsYou,
                    Some(5),
                    Some("permission prompt")
                ),
                ("answered", Status::Working, Some(10), None),
                ("claude", Status::Working, Some(10), None),
            ]
        );
        // Its context, from its own report.
        assert_eq!(got[0].context_pct, Some(25.0));
    }

    #[test]
    fn a_harness_that_reports_its_focus_says_it_without_the_log() {
        use crate::events::{Event, EventKind, EventLog};
        use crate::harness::LiveFocus;
        let (t, mut ctx) = ctx();
        let mut codex = entry("cx", t.path());
        codex.record.harness = Some("codex".into());
        let entries = [codex, entry("claude", t.path())];
        let reported = LiveSession {
            harness: "codex".into(),
            focus: LiveFocus {
                prompt: Some("fix\nthe\u{202e} tests".into()),
                tool: Some("shell".into()),
                tool_summary: Some("cargo test".into()),
                activity: Some(90),
            },
            ..live("cx", Some(LiveStatus::Working), Some(10))
        };
        let live = [reported, live("claude", Some(LiveStatus::Idle), Some(1))];
        let log = EventLog::new(&*ctx.sys, &ctx.paths);
        for (session, harness, ts, kind) in [
            // A hook's event for the Codex session doesn't hide its report.
            (
                "s-cx",
                "codex",
                5000,
                EventKind::SessionEnd {
                    reason: String::new(),
                },
            ),
            (
                "s-claude",
                "claude",
                7000,
                EventKind::Prompt {
                    text: "from the log".into(),
                },
            ),
        ] {
            log.append(&Event {
                v: 1,
                ts,
                machine: MachineId("m".into()),
                harness: Some(harness.into()),
                session: Some(session.into()),
                key: None,
                kind,
            })
            .unwrap();
        }
        let focus = |ctx: &Ctx| {
            let mut got = statuses(ctx, &entries, &live, &Shown::default());
            add_focus(ctx, &mut got);
            got.iter()
                .map(|s| {
                    (
                        s.name.clone().unwrap(),
                        s.last_prompt.clone(),
                        s.last_tool.clone(),
                        s.last_tool_summary.clone(),
                        s.last_activity,
                    )
                })
                .collect::<Vec<_>>()
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            focus(&ctx),
            [
                ("claude".into(), some("from the log"), None, None, Some(7)),
                (
                    "cx".into(),
                    some("fix the tests"),
                    some("shell"),
                    some("cargo test"),
                    Some(90)
                ),
            ]
        );
        // No text kept: the tool's name alone, as the log keeps it.
        ctx.registry.defaults.event_text = false;
        assert_eq!(
            focus(&ctx)[1],
            ("cx".into(), None, some("shell"), None, Some(90))
        );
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
        let all = statuses(&ctx, &entries, &live, &Shown::default());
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

    /// Counts how often it's asked for its tabs.
    #[derive(Default)]
    struct Counting(std::sync::atomic::AtomicU32);

    impl Counting {
        fn get(&self) -> u32 {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl Runner for Counting {
        fn kind(&self) -> RunnerKind {
            RunnerKind::Iterm
        }
        fn launch(
            &self,
            _: &dyn crate::sys::Sys,
            _: &crate::runner::LaunchSpec,
        ) -> crate::Result<crate::runner::Launched> {
            unreachable!()
        }
        fn focus(
            &self,
            _: &dyn crate::sys::Sys,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
        ) -> crate::Result<crate::runner::Focused> {
            unreachable!()
        }
        fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
            unreachable!()
        }
        fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
            unreachable!()
        }
        fn tabs(&self, _: &dyn crate::sys::Sys) -> Option<Tabs> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Some(Tabs::default())
        }
    }

    /// A Claude session running as `pid`, recorded or not.
    fn run_claude(t: &TempDir, sys: &FakeSys, pid: u32, name: &str) {
        let sessions = t.path().join(".claude/sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::write(
            sessions.join(format!("{pid}.json")),
            format!(r#"{{"pid": {pid}, "sessionId": "s-{name}", "cwd": "/w/{name}"}}"#),
        )
        .unwrap();
        sys.add_process(pid, "claude", None);
    }

    #[test]
    fn a_lister_asks_for_tabs_every_fifth_look_or_when_what_runs_changes() {
        let t = TempDir::new().unwrap();
        fs::create_dir_all(t.path().join(".config/yo")).unwrap();
        fs::write(t.path().join(".config/yo/config.json"), "{}").unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        let ctx = Ctx::load(sys.clone(), t.path()).unwrap();
        let runner = Counting::default();
        let runners = Runners::only(&runner);
        let mut lister = Lister::new();
        let want = Want::default();
        // Nothing runs: not asked, and nothing to list.
        let got = lister.look(&ctx, &runners, &want);
        assert_eq!((runner.get(), got.records, got.rows.len()), (0, 0, 0));
        run_claude(&t, &sys, 41, "a");
        // What runs changed.
        lister.look(&ctx, &runners, &want);
        assert_eq!(runner.get(), 1);
        for _ in 2..5 {
            lister.look(&ctx, &runners, &want);
        }
        assert_eq!(runner.get(), 1);
        // The fifth look after the first.
        lister.look(&ctx, &runners, &want);
        assert_eq!(runner.get(), 2);
        lister.look(&ctx, &runners, &want);
        assert_eq!(runner.get(), 2);
        run_claude(&t, &sys, 42, "b");
        lister.look(&ctx, &runners, &want);
        assert_eq!(runner.get(), 3);
    }

    /// A runner of `kind` showing tabs on `ttys`, counting how often it's
    /// asked.
    struct Showing(RunnerKind, &'static [&'static str], Counting);

    impl Runner for Showing {
        fn kind(&self) -> RunnerKind {
            self.0
        }
        fn launch(
            &self,
            _: &dyn crate::sys::Sys,
            _: &crate::runner::LaunchSpec,
        ) -> crate::Result<crate::runner::Launched> {
            unreachable!()
        }
        fn focus(
            &self,
            _: &dyn crate::sys::Sys,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
        ) -> crate::Result<crate::runner::Focused> {
            unreachable!()
        }
        fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
            unreachable!()
        }
        fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
            unreachable!()
        }
        fn tabs(&self, s: &dyn crate::sys::Sys) -> Option<Tabs> {
            self.2.tabs(s);
            Some(Tabs {
                ttys: self.1.iter().map(|t| t.to_string()).collect(),
                ..Tabs::default()
            })
        }
    }

    #[test]
    fn a_session_a_look_records_gets_the_runner_that_shows_it() {
        // Started by hand in a tmux pane in a worktree yo has no record of
        // (#161): recorded as tmux's, so it's reached there, not in iTerm.
        let t = TempDir::new().unwrap();
        let home = t.path();
        fs::create_dir_all(home.join(".config/yo")).unwrap();
        let config = serde_json::json!({"repos": {"a": {"path": home.join("dev/a")}}});
        fs::write(home.join(".config/yo/config.json"), config.to_string()).unwrap();
        let sys = Arc::new(FakeSys::new(home));
        let sessions = home.join(".claude/sessions");
        fs::create_dir_all(&sessions).unwrap();
        for (pid, name, tty) in [(41, "x", "ttys005"), (42, "y", "ttys009")] {
            let wt = home.join(format!("dev/a-worktrees/{name}"));
            fs::create_dir_all(wt.join(".git")).unwrap();
            let s = serde_json::json!({"pid": pid, "sessionId": format!("s-{name}"), "cwd": wt});
            fs::write(sessions.join(format!("{pid}.json")), s.to_string()).unwrap();
            sys.add_process(pid, "claude", Some(tty));
        }
        let ctx = Ctx::load(sys.clone(), home).unwrap();
        let tmux = Showing(RunnerKind::Tmux, &["/dev/ttys005"], Counting::default());
        let got = Lister::new().look(&ctx, &Runners::only(&tmux), &Want::default());
        assert_eq!(got.adopted.len(), 2);
        let runner = |n: &str| ctx.ledger().get(n).unwrap().unwrap().record.runner;
        // y's terminal is no runner's that says: left to the default.
        assert_eq!((runner("x"), runner("y")), (Some(RunnerKind::Tmux), None));
        // Asked once, for both records and the listing.
        assert_eq!(tmux.2.get(), 1);

        // Known now: a look doesn't ask for it again, and a record keeps
        // its runner.
        let iterm = Showing(RunnerKind::Iterm, &["/dev/ttys005"], Counting::default());
        let got = Lister::new().look(&ctx, &Runners::only(&iterm), &Want::default());
        assert!(got.adopted.is_empty());
        assert_eq!(runner("x"), Some(RunnerKind::Tmux));
    }

    #[test]
    fn a_lister_asks_gh_for_each_repos_prs_at_most_once_a_minute() {
        let t = TempDir::new().unwrap();
        let home = t.path();
        fs::create_dir_all(home.join(".config/yo")).unwrap();
        let config = serde_json::json!({"repos": {
            "api": {"path": home.join("api"), "github": "o/api"},
            "web": {"path": home.join("web")},
        }});
        fs::write(home.join(".config/yo/config.json"), config.to_string()).unwrap();
        let ledger = home.join(".local/state/yo/sessions");
        fs::create_dir_all(&ledger).unwrap();
        let sys = Arc::new(FakeSys::new(home));
        for (name, repo, branch) in [
            ("a", "api", "issue_1"),
            ("b", "api", "issue_2"),
            ("c", "web", "x"),
        ] {
            let dir = home.join(name);
            fs::create_dir_all(&dir).unwrap();
            let rec = serde_json::json!({"worktree": dir, "sessionId": format!("s-{name}"), "name": name, "repo": repo});
            fs::write(ledger.join(format!("{name}.json")), rec.to_string()).unwrap();
            let dir = dir.to_string_lossy().into_owned();
            sys.answer_ok("git", &["-C", &dir, "branch", "--show-current"], branch);
        }
        let list = [
            "pr",
            "list",
            "--repo",
            "o/api",
            "--state",
            "all",
            "--limit",
            "800",
            "--json",
            "number,headRefName,state",
        ];
        sys.answer_ok(
            "gh",
            &list,
            r#"[{"number": 7, "headRefName": "issue_1", "state": "OPEN"}]"#,
        );
        sys.set_now(1000);
        let ctx = Ctx::load(sys.clone(), home).unwrap();
        let want = Want {
            prs: true,
            ..Want::default()
        };
        let mut lister = Lister::new();
        let prs = |l: &Listing| -> Vec<(String, Option<u64>)> {
            l.rows
                .iter()
                .map(|s| (s.name.clone().unwrap(), s.pr.as_ref().map(|p| p.number)))
                .collect()
        };
        let asked = || sys.calls().iter().filter(|c| c.program == "gh").count();
        let got = lister.look(&ctx, &Runners::only(Counting::default()), &want);
        // web has no GitHub name to ask by.
        assert_eq!(
            prs(&got),
            [
                ("a".into(), Some(7)),
                ("b".into(), None),
                ("c".into(), None)
            ]
        );
        assert_eq!(asked(), 1);
        sys.set_now(1000 + PRS_EVERY as u64 - 1);
        lister.look(&ctx, &Runners::only(Counting::default()), &want);
        assert_eq!(asked(), 1);
        sys.set_now(1000 + PRS_EVERY as u64);
        lister.look(&ctx, &Runners::only(Counting::default()), &want);
        assert_eq!(asked(), 2);
    }

    #[test]
    fn a_listing_keeps_what_its_filter_keeps_and_counts_every_record() {
        let (t, ctx) = ctx();
        let ledger = t.path().join(".local/state/yo/sessions");
        fs::create_dir_all(&ledger).unwrap();
        for (name, repo) in [("a", "api"), ("b", "web")] {
            fs::write(
                ledger.join(format!("{name}.json")),
                format!(r#"{{"worktree": "/w/{name}", "sessionId": "s-{name}", "name": "{name}", "repo": "{repo}"}}"#),
            )
            .unwrap();
        }
        let want = Want {
            filter: Filter {
                repo: Some("web".into()),
                ..Filter::default()
            },
            ..Want::default()
        };
        let got = Lister::new().look(&ctx, &Runners::only(Counting::default()), &want);
        let names: Vec<_> = got.rows.iter().filter_map(|s| s.name.as_deref()).collect();
        assert_eq!((names, got.records), (vec!["b"], 2));
    }
}
