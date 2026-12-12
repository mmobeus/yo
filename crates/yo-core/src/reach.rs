//! Reaching a session `yo NAME` found: a running one has its tab brought
//! forward and the message typed in (or, asked to, only the message typed,
//! its tab left where it is); a stopped one is resumed with the message as
//! its next prompt. bash's `_yo_reach_row`, `_yo_reach_live` and
//! `_yo_resume_row`.

use std::path::Path;
use std::time::Duration;

use crate::events::EventLog;
use crate::harness::{LiveSession, LiveStatus, PrepareAsk, SessionSpec};
use crate::ledger::{Entry, Record, State, state_of};
use crate::place::{self, PlaceTo};
use crate::plan::{Action, Note, Plan, RelayTo};
use crate::registry::Repo;
use crate::runner::{Focused, LaunchSpec, Runner, Shown, Tab, Typed, Where, WindowChoice, tty_of};
use crate::{Ctx, Error, Result};

/// How to reopen a session.
#[derive(Clone, Debug, Default)]
pub struct ResumeOpts {
    /// Its next prompt.
    pub message: Option<String>,
    /// A model for this run; else the one it last ran on.
    pub model: Option<String>,
    pub window: WindowChoice,
    /// For a running session: type the message without bringing its tab
    /// forward. A stopped one opens in a tab as ever.
    pub background: bool,
    /// How a message reaches a running session.
    pub via: Via,
    /// No person is at the session's tab to see what's typed (`yo mcp`): a
    /// message yo would type with the tab brought forward, since it can't
    /// tell whether the session waits on a prompt, is refused instead.
    pub unattended: bool,
}

/// How a message reaches a running session (`--via`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Via {
    /// Typed into its tab; through the relay when yo can't find its tab
    /// and the relay can reach it (a Claude session).
    #[default]
    Auto,
    /// Typed into its tab, and only that.
    Tab,
    /// Through the relay, and only that: the session gets it as another
    /// session's message ([`crate::harness::Harness::relay`]).
    Relay,
}

/// A running session `yo NAME` reaches: its process, and its id where it's
/// known, as one process may hold several (an app-server's threads).
#[derive(Clone, Copy, Debug)]
pub struct Running<'a> {
    pub pid: u32,
    pub id: Option<&'a str>,
}

/// What reaching a running session types into it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Typing<'a> {
    pub message: Option<&'a str>,
    /// Typed into its terminal with its tab left where it is, the same for
    /// every harness (`Runner::type_line`, as `yo down` types Codex's
    /// `/quit`). Only with a message.
    pub background: bool,
    pub via: Via,
    /// See [`ResumeOpts::unattended`].
    pub unattended: bool,
}

/// A running session's tab: brought forward, with the message typed in,
/// or only the message typed if `typing` says so. `harness` (its name) says
/// how else to reach it, if its tab can't be found; one yo doesn't know
/// offers no other way.
///
/// A message typed in the background ends with Enter that nobody sees, so
/// it's planned against what the session is doing ([`unseen`]), and checked
/// again just before it's typed ([`crate::plan::execute`]).
pub fn plan_focus(
    ctx: &Ctx,
    harness: &str,
    running: Running<'_>,
    at: Where<'_>,
    label: &str,
    rc: Option<&str>,
    typing: Typing<'_>,
) -> Result<Plan> {
    let message = typing.message.filter(|m| !m.is_empty());
    let live = ctx.live();
    let Running { pid, id } = running;
    let me = |l: &&LiveSession| l.pid == pid && id.is_none_or(|i| l.id == i);
    let takes_relay = ctx.harness(harness).is_ok_and(|h| h.relay().is_some());
    // Its name to the relay: what its harness calls it, which for a session
    // yo started is the name yo gave it.
    let own_name = live
        .iter()
        .find(me)
        .and_then(|l| l.name.clone())
        .filter(|n| !n.is_empty() && takes_relay);
    // A name another live session of its harness has too could reach
    // either: the relay addresses by name only.
    let shared_name = own_name.as_ref().is_some_and(|n| {
        live.iter()
            .filter(|l| l.harness == harness && l.name.as_ref() == Some(n))
            .count()
            > 1
    });
    let relay_name = own_name.clone().filter(|_| !shared_name);
    // Its record, if yo has one: the relay runs its repo's and profile's
    // command.
    let entries = ctx.ledger().all();
    let entry_of = |l: &LiveSession| {
        entries.iter().find(|e| {
            e.record.id() == Some(l.id.as_str())
                && e.record
                    .harness
                    .as_deref()
                    .unwrap_or(crate::harness::DEFAULT)
                    == harness
        })
    };
    let relay_to = relay_name.clone().map(|name| {
        let e = live.iter().find(me).and_then(entry_of);
        RelayTo {
            name,
            command: command_for(ctx, harness, e),
        }
    });
    if typing.via == Via::Relay {
        let Some(m) = message else {
            return Err(Error::Refused(
                "--via=relay needs a message: the relay only carries one".to_string(),
            ));
        };
        if !takes_relay {
            return Err(Error::Refused(format!(
                "{label} runs on {harness}, which has no relay: only typing into its tab reaches it"
            )));
        }
        if let (true, Some(n)) = (shared_name, &own_name) {
            return Err(Error::Refused(format!(
                "more than one running {harness} session is named {n}, and the relay addresses sessions by name: it couldn't tell {label} from the other"
            )));
        }
        let Some(to) = relay_to else {
            return Err(Error::Refused(format!(
                "yo can't tell {label}'s name, which the relay addresses it by"
            )));
        };
        return plan_relay(harness, label, to, m);
    }
    // One its harness runs in the background is taken over in a tab.
    if let Some(l) = live.iter().find(|l| me(l) && l.background.is_some()) {
        let e = entry_of(l);
        return plan_take_over(
            ctx,
            &TakeOverAsk {
                harness,
                bg: l.background.as_deref().unwrap_or_default(),
                dir: e.map_or(&l.cwd, |e| &e.record.worktree),
                entry: e,
                label,
                window: WindowChoice::Config,
                running: true,
            },
            typing,
            relay_name.filter(|_| typing.via == Via::Auto && message.is_some()),
        );
    }
    // A session in a shared server has no tab of its own to find.
    if let Some(how) = live
        .iter()
        .find(|l| me(l) && l.shared.is_some())
        .and_then(|l| l.shared.clone())
    {
        let lost = if message.is_some() {
            " (your message was not delivered)"
        } else {
            ""
        };
        return Ok(Plan {
            notes: vec![
                Note::Info(format!(
                    "{label} is running in a background server shared with other sessions, which yo can't reach{lost};"
                )),
                Note::Detail(how),
            ],
            actions: Vec::new(),
        });
    }
    let mut notes = Vec::new();
    let background = typing.background
        && message.is_some()
        && match unseen(ctx, harness, live.iter().find(me), label, typing.unattended)? {
            None => true,
            Some(n) => {
                notes.push(n);
                false
            }
        };
    let reach = ctx.harness(harness).ok().and_then(|h| h.reach_hint(rc));
    let tty = ctx.sys.procs().tty(pid).map(|t| {
        if t.starts_with("/dev/") {
            t
        } else {
            format!("/dev/{t}")
        }
    });
    Ok(Plan {
        notes,
        actions: vec![Action::Focus {
            runner: at.runner,
            harness: harness.to_string(),
            pid,
            tty,
            tab: at.tab.map(str::to_string),
            label: label.to_string(),
            reach,
            message: message.map(str::to_string),
            background,
            unattended: typing.unattended,
            relay: relay_to.filter(|_| typing.via == Via::Auto && message.is_some()),
        }],
    })
}

/// `harness`'s command for the session `e` records, under its repo and
/// profile, as resuming it would run; with no record, the harness's
/// default.
fn command_for(ctx: &Ctx, harness: &str, e: Option<&Entry>) -> String {
    let reg = &ctx.registry;
    let Ok(h) = ctx.harness(harness) else {
        return String::new();
    };
    let repo = e.and_then(|e| repo_of(ctx, e));
    let picked = e
        .and_then(|e| e.record.profile.as_deref())
        .filter(|p| reg.profile(p).is_some());
    h.command(reg, repo, picked)
}

/// `message` sent through `harness`'s relay to its session named `to`
/// (what `label` names, for the progress). A name with a control
/// character (a newline, say) is refused: no session has one, and it
/// could steer the relay.
pub fn plan_relay(harness: &str, label: &str, to: RelayTo, message: &str) -> Result<Plan> {
    let n = &to.name;
    if n.trim().is_empty() || n.len() > 200 || n.chars().any(char::is_control) {
        return Err(Error::Refused(format!(
            "'{}' can't be a session's name: the relay won't take it",
            n.escape_default()
        )));
    }
    Ok(Plan {
        notes: Vec::new(),
        actions: vec![Action::Relay {
            harness: harness.to_string(),
            label: label.to_string(),
            to,
            message: message.to_string(),
        }],
    })
}

/// `yo NAME --via=relay 'message'`: what NAME resolved to (`found`),
/// reached through the relay only, never started or resumed. A running
/// session is relayed to by its name; a NAME yo has no session for is
/// taken as one ([`plan_relay_named`]). An agent, a home with no session,
/// and a stopped session are refused.
pub fn plan_relay_to(
    ctx: &Ctx,
    found: &crate::resolve::Resolved,
    name: &str,
    message: &str,
) -> Result<Plan> {
    use crate::resolve::{HomeTarget, Resolved};
    let typing = Typing {
        message: Some(message),
        background: false,
        via: Via::Relay,
        unattended: false,
    };
    let opts = ResumeOpts {
        message: Some(message.to_string()),
        via: Via::Relay,
        ..ResumeOpts::default()
    };
    match found {
        Resolved::New | Resolved::NearCommand { .. } => plan_relay_named(ctx, name, message),
        Resolved::Agent(n) => Err(Error::Refused(format!(
            "{n} is an agent; --via=relay takes a running session's name (yo sessions lists them)"
        ))),
        Resolved::Home {
            target: HomeTarget::New,
            ..
        } => Err(Error::Refused(format!(
            "no session is running in {name}'s home for the relay to reach"
        ))),
        Resolved::Live(l) => plan_focus(
            ctx,
            &l.harness,
            Running {
                pid: l.pid,
                id: Some(&l.id),
            },
            Where::default(),
            name,
            None,
            typing,
        ),
        Resolved::Home {
            target: HomeTarget::Live(l),
            ..
        } => plan_focus(
            ctx,
            &l.harness,
            Running {
                pid: l.pid,
                id: Some(&l.id),
            },
            Where::default(),
            &format!("{name}'s home"),
            None,
            typing,
        ),
        Resolved::Ledger(e, st) => {
            let label = e.record.name.clone().unwrap_or_else(|| name.to_string());
            plan_reach(ctx, e, *st, &label, &opts)
        }
        Resolved::Home {
            target: HomeTarget::Ledger(e, st),
            ..
        } => {
            let label = format!("{name}'s home ({})", e.record.name.as_deref().unwrap_or(""));
            plan_reach(ctx, e, *st, &label, &opts)
        }
    }
}

/// `message` sent through the relay to a session yo has none named `name`
/// for: one started outside yo (Claude's `claude --bg`, say), which only
/// the relay can look up by its name. The first harness with a relay
/// carries it.
pub fn plan_relay_named(ctx: &Ctx, name: &str, message: &str) -> Result<Plan> {
    let Some(h) = ctx.harnesses.iter().find(|h| h.relay().is_some()) else {
        return Err(Error::Refused(
            "no harness yo has can relay a message".to_string(),
        ));
    };
    let to = RelayTo {
        name: name.to_string(),
        command: h.command(&ctx.registry, None, None),
    };
    let mut plan = plan_relay(h.name(), name, to, message)?;
    plan.notes.push(Note::Info(format!(
        "yo has no session named {name}: the relay looks for a {} session of that name",
        h.name()
    )));
    Ok(plan)
}

/// Whether a message can be typed unseen into `l`, a running session of
/// `harness` as yo found it (if it did): refused if it waits on a person (Enter could answer a
/// permission prompt); a note saying why, if yo can't tell, and it's to be
/// typed with its tab brought forward, as a focused send is, unless
/// `unattended` (nobody's there to see it), when it's refused too. Best effort:
/// a session can reach a prompt between this and the typing, and Claude's
/// session file can lag one.
pub(crate) fn unseen(
    ctx: &Ctx,
    harness: &str,
    l: Option<&LiveSession>,
    label: &str,
    unattended: bool,
) -> Result<Option<Note>> {
    match waits(ctx, harness, l) {
        Waits::No => Ok(None),
        Waits::Yes(why) => {
            let on = why.map_or_else(String::new, |w| format!(" ({w})"));
            Err(Error::Refused(format!(
                "{label} is waiting on you{on}, so yo didn't type your message: \
                 unseen, its Enter could answer that. Bring its tab forward (yo NAME without --no-focus, or yo tui's Enter) and answer it first"
            )))
        }
        Waits::Unknown(why) if unattended => {
            let because = why.map_or_else(String::new, |w| format!(" ({w})"));
            Err(Error::Refused(format!(
                "yo can't tell whether {label} is waiting on a prompt{because}, so it didn't type your message: \
                 with nobody at its tab, its Enter could answer one"
            )))
        }
        Waits::Unknown(why) => {
            let because = why.map_or_else(String::new, |w| format!(" ({w})"));
            Ok(Some(Note::Info(format!(
                "yo can't tell whether {label} is waiting on a prompt{because}, so it types your message with its tab brought forward"
            ))))
        }
    }
}

/// Brings forward `l`'s session (of `harness`, on `tty`, in `tab`), typing
/// `message`, if any. One known not to be at a prompt gets the message and
/// its Enter first, so keys the person presses meanwhile stay in the window
/// they're in, rather than join it (#230). Any other is shown first, then
/// typed into, so an Enter that could answer a prompt is never unseen.
pub(crate) fn focus(
    ctx: &Ctx,
    runner: &dyn Runner,
    harness: &str,
    l: Option<&LiveSession>,
    tty: Option<&str>,
    tab: Option<&str>,
    message: Option<&str>,
) -> Result<Focused> {
    let sys = &*ctx.sys;
    if let (Some(t), Some(m)) = (tty, message)
        && waits(ctx, harness, l) == Waits::No
        && runner.type_line(sys, t, "", m) == Typed::Yes
    {
        return Ok(match runner.focus(sys, t, tab, None)? {
            // Its tab went, or changed, since: the message is in all the
            // same, so it mustn't read as undelivered and be sent again.
            Focused::NotFound | Focused::TabOnly => Focused::Yes,
            shown => shown,
        });
    }
    runner.focus(sys, tty.unwrap_or(""), tab, message)
}

/// Whether a running session waits on a person, as far as yo can tell.
#[derive(Debug, PartialEq)]
enum Waits {
    /// It does, on what if it says.
    Yes(Option<String>),
    No,
    /// yo can't tell, and why if there's something to do about it: its
    /// harness says nothing yo knows, or says it's working but can't say
    /// when it stops at a prompt.
    Unknown(Option<String>),
}

/// What `l`, a session of `harness` running, waits on. Idle is never at a
/// prompt (a prompt comes within a turn). Working is known for a harness
/// that says when it waits ([`crate::harness::Capabilities::says_waiting`]).
/// For one whose hook logs a prompt (Codex's `PermissionRequest`), a prompt
/// logged since it last wrote is one, as `yo sessions` reads it
/// ([`crate::status::asked`]); none logged says it isn't only if the log
/// could be read and yo's hooks are current and approved, since otherwise
/// a prompt would go unlogged.
fn waits(ctx: &Ctx, harness: &str, l: Option<&LiveSession>) -> Waits {
    let (Some(l), Ok(h)) = (l, ctx.harness(harness)) else {
        return Waits::Unknown(None);
    };
    match &l.status {
        Some(LiveStatus::Waiting(why)) => Waits::Yes(why.clone()),
        Some(LiveStatus::Idle) => Waits::No,
        Some(LiveStatus::Working) if h.capabilities().says_waiting => Waits::No,
        Some(LiveStatus::Working) => {
            let Some(hook) = h.global_hook(&*ctx.sys) else {
                return Waits::Unknown(None);
            };
            let needs = EventLog::new(&*ctx.sys, &ctx.paths).needs_input(&[(&l.harness, &l.id)]);
            if let Some((_, why)) = crate::status::asked(&needs, l) {
                return Waits::Yes(why);
            }
            let name = h.name();
            Waits::Unknown(Some(if !needs.complete {
                "yo couldn't read its event log".to_string()
            } else if hook.installed.is_none() {
                format!("yo's {name} hooks aren't installed: yo setup adds them")
            } else if !hook.current {
                format!("yo's {name} hooks aren't current: yo setup fixes that")
            } else if !hook.approved {
                format!("yo's {name} hooks aren't approved: yo setup fixes that")
            } else {
                return Waits::No;
            }))
        }
        _ => Waits::Unknown(None),
    }
}

/// Where `l`, a running session `yo NAME` found by its own name, is: as
/// the ledger record holding its id says, if there's one; else in the
/// runner that shows its terminal (what `shown` gives, asked only then);
/// else iTerm's, as for a record naming none.
pub fn where_live<'a>(
    ctx: &Ctx,
    entries: &'a [Entry],
    l: &LiveSession,
    shown: impl FnOnce() -> Shown,
) -> Where<'a> {
    if let Some(e) = entries.iter().find(|e| {
        e.record.session_id.as_deref() == Some(l.id.as_str())
            && e.record
                .harness
                .as_deref()
                .unwrap_or(crate::harness::DEFAULT)
                == l.harness
    }) {
        return Where::of(&e.record);
    }
    if tty_of(&*ctx.sys, l.pid).is_none() {
        return Where::default();
    }
    let runner = crate::runner::showing(&*ctx.sys, &shown(), l).unwrap_or_default();
    Where { runner, tab: None }
}

/// What [`plan_take_over`] takes over.
struct TakeOverAsk<'a> {
    harness: &'a str,
    bg: &'a str,
    /// Where its tab opens.
    dir: &'a Path,
    /// Its ledger record, if yo has one: where the tab is recorded, and
    /// what it's titled and grouped by.
    entry: Option<&'a Entry>,
    label: &'a str,
    window: WindowChoice,
    running: bool,
}

/// A background session taken over: its takeover tab brought forward, or
/// a new one opened running its harness's take over command (which, for
/// a stopped one, starts it again), with the message typed in. With
/// `typing.background`, the message is typed into a takeover tab without
/// bringing it forward, or with none, relayed to `relay`.
fn plan_take_over(
    ctx: &Ctx,
    t: &TakeOverAsk<'_>,
    typing: Typing<'_>,
    relay: Option<String>,
) -> Result<Plan> {
    let reg = &ctx.registry;
    let h = ctx.harness(t.harness)?;
    let b = h
        .background()
        .ok_or_else(|| crate::harness::no_background(t.harness))?;
    let rec = t.entry.map(|e| &e.record);
    let repo = t.entry.and_then(|e| repo_of(ctx, e));
    let picked = rec
        .and_then(|r| r.profile.as_deref())
        .filter(|p| reg.profile(p).is_some());
    let label_of = repo
        .map(|x| x.key.clone())
        .or_else(|| reg.profile_of(repo, picked).map(|p| p.name.clone()))
        .unwrap_or_else(|| basename(t.dir));
    let command = h.command(reg, repo, picked);
    let message = typing.message.filter(|m| !m.is_empty());
    let mut notes = Vec::new();
    // A harness that takes a message in the person's voice with no tab
    // (Codex's server) gets it that way, running or not: sending starts a
    // stopped one again. Nothing is typed, so no Enter can answer a prompt;
    // one waiting on the person is said to be, as it still will be.
    if let Some(m) = message
        && b.sends()
        && typing.via == Via::Auto
    {
        if t.running {
            let live = ctx.live();
            let l = live
                .iter()
                .find(|l| l.harness == t.harness && l.background.as_deref() == Some(t.bg));
            if let Waits::Yes(why) = waits(ctx, t.harness, l) {
                let on = why.map_or_else(String::new, |w| format!(" ({w})"));
                notes.push(Note::Warn(format!(
                    "{} is waiting on you{on}: your message goes in, and it still waits; yo {} takes it over to answer",
                    t.label, t.label
                )));
            }
        } else {
            notes.push(Note::Info(format!(
                "{} is stopped: sending to it starts it again",
                t.label
            )));
        }
        return Ok(Plan {
            notes,
            actions: vec![Action::SendBackground {
                harness: t.harness.to_string(),
                label: t.label.to_string(),
                bg: t.bg.to_string(),
                command,
                message: m.to_string(),
            }],
        });
    }
    if !t.running {
        notes.push(Note::Info(format!(
            "{} is stopped: taking it over starts it again",
            t.label
        )));
    }
    // Typed unseen into a takeover tab, as for any session: planned against
    // what it's doing, and checked again just before typing.
    let mut background = typing.background && message.is_some() && t.running;
    if background {
        let live = ctx.live();
        let l = live
            .iter()
            .find(|l| l.harness == t.harness && l.background.as_deref() == Some(t.bg));
        if let Some(n) = unseen(ctx, t.harness, l, t.label, typing.unattended)? {
            notes.push(n);
            background = false;
        }
    }
    Ok(Plan {
        notes,
        actions: vec![Action::TakeOver {
            harness: t.harness.to_string(),
            bg: t.bg.to_string(),
            label: t.label.to_string(),
            tab: rec.and_then(|r| r.tab().map(str::to_string)),
            launch: LaunchSpec {
                dir: t.dir.to_path_buf(),
                title: rec
                    .and_then(|r| r.title.clone())
                    .unwrap_or_else(|| t.label.to_string()),
                argv: b.take_over(&*ctx.sys, &command, t.bg),
                window: t.window,
                // The runner it was taken over in before; else where new
                // sessions launch.
                runner: rec.map_or_else(|| ctx.launch_runner(None), |r| r.runner()),
                group: reg.window_group(repo, picked).replace("{repo}", &label_of),
                record: t.entry.map(|e| e.key.clone()),
                reuse: false,
            },
            message: message.map(str::to_string),
            background,
            unattended: typing.unattended,
            relay: relay.map(|name| RelayTo { name, command }),
        }],
    })
}

/// A ledger session, as `yo NAME` reaches it: focused if it's running,
/// else resumed. `label` is what the progress calls it. A stopped
/// background session is taken over, which starts it again in its tab.
pub fn plan_reach(ctx: &Ctx, e: &Entry, st: State, label: &str, o: &ResumeOpts) -> Result<Plan> {
    if let (Some(bg), State::Ready | State::Ended | State::NoId) = (e.record.background(), st)
        && o.via == Via::Auto
    {
        let harness = e
            .record
            .harness
            .as_deref()
            .unwrap_or(crate::harness::DEFAULT);
        return plan_take_over(
            ctx,
            &TakeOverAsk {
                harness,
                bg,
                dir: &e.record.worktree,
                entry: Some(e),
                label,
                window: o.window,
                running: false,
            },
            Typing {
                message: o.message.as_deref(),
                background: false,
                via: o.via,
                unattended: o.unattended,
            },
            None,
        );
    }
    match st {
        State::Running { pid } => plan_focus(
            ctx,
            e.record
                .harness
                .as_deref()
                .unwrap_or(crate::harness::DEFAULT),
            Running {
                pid,
                id: e.record.id(),
            },
            Where::of(&e.record),
            label,
            e.record.remote_control.as_deref(),
            Typing {
                message: o.message.as_deref(),
                background: o.background,
                via: o.via,
                unattended: o.unattended,
            },
        ),
        _ if o.via == Via::Relay => Err(Error::Refused(format!(
            "{label} isn't running, and the relay reaches running sessions only; without --via, yo NAME 'text' resumes it with your message"
        ))),
        _ if o.via == Via::Tab => Err(Error::Refused(format!(
            "{label} isn't running, and --via=tab types into a running session's tab only; without --via, yo NAME 'text' resumes it with your message"
        ))),
        _ => plan_resume(ctx, e, o),
    }
}

/// The ledger session `key` names, brought to the front (`yo tui`'s
/// Enter): only one that's running, since reaching a stopped one would
/// resume it.
pub fn plan_focus_key(ctx: &Ctx, key: &str) -> Result<Plan> {
    let e = entry(ctx, key)?;
    let label = e.record.name.clone().unwrap_or_else(|| key.to_string());
    match state_of(&e.record, &ctx.live()) {
        st @ State::Running { .. } => plan_reach(ctx, &e, st, &label, &ResumeOpts::default()),
        _ => Err(Error::Refused(format!(
            "{label} isn't running (yo resume {label} reopens it)"
        ))),
    }
}

/// The ledger session `key` names exactly (the yo API's keys).
pub fn entry(ctx: &Ctx, key: &str) -> Result<Entry> {
    ctx.ledger()
        .all()
        .into_iter()
        .find(|e| e.key.0 == key)
        .ok_or_else(|| Error::Refused(format!("no session '{key}' in the ledger")))
}

/// The ledger key `s` names, for the yo API's callers that take a name
/// too (`yo mcp`): itself when it's a key, else the one session whose name
/// or id it is. Left as it is otherwise, for [`entry`] to refuse.
pub fn key_named(ctx: &Ctx, s: String) -> String {
    let all = ctx.ledger().all();
    if all.iter().any(|e| e.key.0 == s) {
        return s;
    }
    let mut named = all
        .iter()
        .filter(|e| e.record.name.as_deref() == Some(&s) || e.record.id() == Some(&s));
    match (named.next(), named.next()) {
        (Some(e), None) => e.key.0.clone(),
        _ => s,
    }
}

/// Why `yo resume` won't reopen `e`, if it won't: it's running (with its
/// tab or without), its directory is gone, or it has no id. `shown` (what
/// the runner shows) is asked only for a running one.
pub fn check_resume(
    ctx: &Ctx,
    e: &Entry,
    live: &[LiveSession],
    shown: impl FnOnce() -> Shown,
) -> Result<()> {
    let name = e.record.name.clone().unwrap_or_else(|| e.key.0.clone());
    match state_of(&e.record, live) {
        State::Running { pid } => {
            if tabless(ctx, &e.record, live, &shown()).is_some() {
                return Err(Error::Refused(format!(
                    "{name} is still running (pid {pid}), but its tab was closed; end it with kill -HUP {pid}, then yo resume {name}"
                )));
            }
            Err(Error::Refused(format!(
                "{name} is already running (pid {pid})"
            )))
        }
        State::Gone => Err(Error::Refused(format!(
            "{name}'s directory is gone: {}",
            e.record.worktree.display()
        ))),
        State::NoId => Err(Error::Refused(format!(
            "{name} has no recorded session id to resume"
        ))),
        State::Ready | State::Ended => Ok(()),
    }
}

/// The pid of `rec`'s session, if it's running but its tab is gone (what
/// the runner shows, `shown`, holds neither its terminal nor its tab).
pub fn tabless(ctx: &Ctx, rec: &Record, live: &[LiveSession], shown: &Shown) -> Option<u32> {
    match state_of(rec, live) {
        // A shared server never had a tab, and isn't one to end; nor has a
        // background session, which needs none.
        State::Running { pid }
            if live
                .iter()
                .any(|l| l.pid == pid && (l.shared.is_some() || l.background.is_some())) =>
        {
            None
        }
        State::Running { pid } => {
            let kind = rec.runner();
            // A runner that can't say what it shows never says gone: no
            // need to look its terminal up.
            let tabs = shown.of(kind)?;
            let tty = tty_of(&*ctx.sys, pid);
            (kind.tab_of(Some(tabs), rec.tab(), tty.as_deref()) == Tab::Gone).then_some(pid)
        }
        _ => None,
    }
}

/// How much longer than its runner's undo window [`await_tabless`] waits
/// for a session.
pub const EXIT_SPARE: Duration = Duration::from_secs(1);
const EXIT_POLL: Duration = Duration::from_millis(500);

/// A session whose tab was just closed (iTerm quit, its windows closed) may
/// still be on its way out: its runner ends it after its undo window
/// ([`crate::runner::RunnerKind::undo_window`]). Waits up to that and
/// [`EXIT_SPARE`] for those among `entries` to exit, so `resume-all`
/// resumes them rather than skipping them, and returns the live sessions
/// then. `None`: there were none to wait for.
pub fn await_tabless(
    ctx: &Ctx,
    entries: &[Entry],
    shown: &Shown,
    live: &[LiveSession],
) -> Option<Vec<LiveSession>> {
    let any = |live: &[LiveSession]| {
        entries
            .iter()
            .any(|e| tabless(ctx, &e.record, live, shown).is_some())
    };
    // The longest undo window among those waited for.
    let wait = entries
        .iter()
        .filter(|e| tabless(ctx, &e.record, live, shown).is_some())
        .map(|e| e.record.runner().undo_window())
        .max()?
        + EXIT_SPARE;
    let mut now = live.to_vec();
    let mut waited = Duration::ZERO;
    while waited < wait && any(&now) {
        ctx.sys.sleep(EXIT_POLL);
        waited += EXIT_POLL;
        now = ctx.live();
    }
    Some(now)
}

/// A guest repo a session was created in is registered only for that run:
/// registers it again, from its clone, so the session resumes with it.
pub fn ensure_guest(ctx: &mut Ctx, e: &Entry) -> Result<Vec<Note>> {
    match unregistered_guest(ctx, e) {
        Some(guest) => place::place(ctx, &guest, &PlaceTo::Guest).map(|(_, n)| n),
        None => Ok(Vec::new()),
    }
}

/// The guest repo (`owner/repo`) a record was created in, when it isn't
/// registered now: what [`ensure_guest`] would place (and maybe clone)
/// before planning. A dry run stops there instead.
pub fn unregistered_guest(ctx: &Ctx, e: &Entry) -> Option<String> {
    let r = &e.record;
    let (Some(key), Some(guest)) = (&r.repo, &r.guest) else {
        return None;
    };
    let known = ctx.registry.repo(key).is_some()
        || ctx
            .registry
            .repo_for_url(&*ctx.sys, &format!("https://github.com/{guest}"))
            .is_some();
    (!known).then(|| guest.clone())
}

/// The repo a record was created in, as it's registered now.
fn repo_of<'a>(ctx: &'a Ctx, e: &Entry) -> Option<&'a Repo> {
    let r = &e.record;
    let key = r.repo.as_deref()?;
    ctx.registry.repo(key).or_else(|| {
        let g = r.guest.as_deref()?;
        ctx.registry
            .repo_for_url(&*ctx.sys, &format!("https://github.com/{g}"))
    })
}

/// Relaunches a ledger session under the repo and profile it was created
/// with, so it gets the same settings layer, memory and window.
pub fn plan_resume(ctx: &Ctx, e: &Entry, o: &ResumeOpts) -> Result<Plan> {
    let reg = &ctx.registry;
    let r = &e.record;
    let harness = ctx.harness_of(r)?;
    let name = r.name.clone().unwrap_or_else(|| e.key.0.clone());
    crate::create::check_flags(harness, o.model.is_some(), None)?;
    let repo = repo_of(ctx, e);
    // A background session starts again in the background, as it was; with
    // a message, it's reached as `yo NAME 'text'` reaches it.
    if let (Some(bg), Some(b)) = (r.background(), harness.background()) {
        if o.message.as_deref().is_some_and(|m| !m.is_empty()) {
            return plan_reach(ctx, e, State::Ready, &name, o);
        }
        let picked = r.profile.as_deref().filter(|p| reg.profile(p).is_some());
        let command = harness.command(reg, repo, picked);
        // Nothing to start: it starts again when it's needed. (Without
        // its session id, there's nothing to resume: refused below.)
        let Some(call) = b.wake(&command, r.id().unwrap_or(bg)) else {
            return Ok(Plan {
                notes: vec![Note::Info(format!(
                    "{name} runs in the background, and starts again when it's taken over (yo {name}) or sent a message (yo {name} 'text')"
                ))],
                actions: Vec::new(),
            });
        };
        if r.id().is_none() {
            return Err(Error::Refused(format!(
                "{name} has no session id to resume (yo {name} takes it over, which starts it again)"
            )));
        }
        let mut plan = Plan::default();
        if o.model.is_some() {
            plan.notes.push(Note::Warn(format!(
                "{name} runs in the background, and starts again with the model it had; --model is left out"
            )));
        }
        plan.actions.push(Action::StartBackground {
            harness: harness.name().to_string(),
            label: name,
            dir: r.worktree.clone(),
            call,
            record: e.key.clone(),
            woke: true,
        });
        return Ok(plan);
    }
    let id = r
        .id()
        .ok_or_else(|| Error::Refused(format!("{name} has no session id to resume")))?;
    let mut plan = Plan::default();
    if let (Some(k), None) = (&r.repo, repo) {
        plan.notes.push(Note::Warn(format!(
            "repo '{k}' is no longer configured; resuming {name} without its settings"
        )));
    }
    let picked = match r.profile.as_deref() {
        Some(p) if reg.profile(p).is_some() => Some(p),
        Some(p) => {
            plan.notes.push(Note::Warn(format!(
                "profile '{p}' is no longer defined; resuming {name} without it"
            )));
            None
        }
        None => None,
    };
    let agent = r
        .agent
        .as_deref()
        .map(|a| format!(" as {a}"))
        .unwrap_or_default();
    plan.notes.push(Note::Info(format!(
        "resuming {name} ({id}) in {}{agent}",
        r.worktree.display()
    )));
    let label = repo
        .map(|x| x.key.clone())
        .or_else(|| reg.profile_of(repo, picked).map(|p| p.name.clone()))
        .unwrap_or_else(|| basename(&r.worktree));
    let command = harness.command(reg, repo, picked);
    let prepared = harness.prepare(
        ctx,
        &PrepareAsk {
            repo,
            picked,
            label: &label,
            dir: &r.worktree,
            mode: r.mode_or_default(),
            trusted_clone: None,
            // As it was trusted at launch: a record made in a guest repo
            // says so itself, whatever guest this run has registered since.
            trusted: r.mode_or_default() == crate::registry::Mode::Worktree
                && r.guest.is_none()
                && repo.is_some_and(|x| crate::create::trusted(ctx, x)),
            command: &command,
            background: false,
        },
    )?;
    plan.notes.extend(prepared.notes);
    plan.actions.extend(prepared.actions);
    let spec = SessionSpec {
        command,
        dir: r.worktree.clone(),
        name: name.clone(),
        id: Some(id.to_string()),
        model: o.model.clone(),
        persona: r.agent.clone(),
        codename: r.codename.clone().unwrap_or_default(),
        first_message: o.message.clone().filter(|m| !m.is_empty()),
        settings: prepared.settings,
        args: prepared.args,
        remote_control: r.remote_control.clone(),
    };
    let mut argv = harness.resume_command(id, &spec);
    argv.env
        .insert(0, ("YO_SESSION_KEY".into(), e.key.0.clone()));
    plan.actions.push(Action::Launch(LaunchSpec {
        dir: r.worktree.clone(),
        title: r.title.clone().unwrap_or(name),
        argv,
        window: o.window,
        // The runner it ran on before, whatever new sessions launch on.
        runner: r.runner(),
        group: reg.window_group(repo, picked).replace("{repo}", &label),
        record: Some(e.key.clone()),
        reuse: o.window == WindowChoice::Config,
    }));
    Ok(plan)
}

fn basename(p: &Path) -> String {
    p.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use super::*;
    use crate::fake::{FakeSys, TempDir};
    use crate::ledger::{Key, Record};
    use crate::plan::{Report, execute};
    use crate::runner::{Launched, Recorder, RunnerKind, Runners, Tabs, Typed, Untouched};

    const ID: &str = "abcdef12-0000-4000-8000-000000000000";

    fn ctx(t: &TempDir) -> (Ctx, Arc<FakeSys>) {
        let h = t.path().display();
        fs::create_dir_all(t.path().join("src/api-worktrees/feat")).unwrap();
        let cfg = t.path().join("c.json");
        fs::write(
            &cfg,
            format!(
                r#"{{"profiles": {{"p": {{"windowGroup": "g-{{repo}}",
                        "repos": {{"api": {{"path": "{h}/src/api"}}}}}}}}}}"#
            ),
        )
        .unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
        (Ctx::load(sys.clone(), t.path()).unwrap(), sys)
    }

    fn entry(t: &TempDir) -> Entry {
        Entry {
            key: Key("src__api-worktrees__feat".into()),
            record: Record {
                worktree: t.path().join("src/api-worktrees/feat"),
                session_id: Some(ID.into()),
                name: Some("feat".into()),
                title: Some("[api] feat".into()),
                repo: Some("api".into()),
                profile: Some("p".into()),
                agent: Some("cindy".into()),
                ..Record::default()
            },
        }
    }

    fn launch(p: &Plan) -> &LaunchSpec {
        p.actions
            .iter()
            .find_map(|a| match a {
                Action::Launch(l) => Some(l),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn a_key_is_itself_else_the_one_session_named_so() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        for (key, name, id) in [
            ("k1", "alpha", "s-1"),
            ("k2", "twin", "s-2"),
            ("k3", "twin", "s-3"),
        ] {
            let mut e = Entry {
                key: Key(key.into()),
                record: Record {
                    session_id: Some(id.into()),
                    name: Some(name.into()),
                    ..entry(&t).record
                },
            };
            c.ledger().write(&mut e).unwrap();
        }
        let key = |s: &str| key_named(&c, s.into());
        assert_eq!(key("k1"), "k1");
        assert_eq!(key("alpha"), "k1");
        assert_eq!(key("s-3"), "k3");
        // Two named so, or none: left for `entry` to refuse.
        assert_eq!(key("twin"), "twin");
        assert_eq!(key("gone"), "gone");
    }

    #[test]
    fn a_session_in_a_shared_daemon_is_never_tabless() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let fake = crate::fake::FakeCodex { sys: &sys };
        fake.running(&[("c1", 40, t.path())]);
        // Its record holds a tab (yo launched it once) that isn't open.
        let rec = Record {
            session_id: Some("c1".into()),
            harness: Some("codex".into()),
            tab: Some("pty-A/1".into()),
            ..entry(&t).record
        };
        let shown = Shown::iterm(Tabs::default());
        // In a TUI of its own, that's a session whose tab is gone.
        assert_eq!(tabless(&c, &rec, &c.live(), &shown), Some(40));
        fake.daemon(40);
        assert_eq!(tabless(&c, &rec, &c.live(), &shown), None);
    }

    /// `entry`, on the second runner, in its tab `@3`.
    fn on_second(t: &TempDir) -> Entry {
        let mut e = entry(t);
        e.record.runner = Some(RunnerKind::Second);
        e.record.tab = Some("@3".into());
        e
    }

    #[test]
    fn a_recorded_tab_is_checked_by_its_records_runner() {
        let t = TempDir::new().unwrap();
        let mut e = on_second(&t);
        assert_eq!(e.record.tab(), Some("@3"));
        e.record.tab = Some("pty-W/40".into());
        assert_eq!(e.record.tab(), None);
        e.record.runner = None;
        assert_eq!(e.record.tab(), Some("pty-W/40"));
    }

    #[test]
    fn a_running_session_is_reached_through_its_records_runner() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let e = on_second(&t);
        let o = ResumeOpts {
            message: Some("hi".into()),
            ..ResumeOpts::default()
        };
        let p = plan_reach(&c, &e, State::Running { pid: 43 }, "feat", &o).unwrap();
        assert!(matches!(
            &p.actions[..],
            [Action::Focus { runner: RunnerKind::Second, tab: Some(t), .. }] if t == "@3"
        ));
        let second = Recorder::default();
        execute(
            &c,
            &p,
            &Runners::pair(Untouched, &second),
            &mut Said::default(),
        )
        .unwrap();
        assert_eq!(second.calls(), [r#"focus Some("@3") Some("hi")"#]);
    }

    /// A focused send: typed before the tab comes forward only when the
    /// session is known not to be at a prompt (#230).
    #[test]
    fn a_message_goes_first_only_to_a_session_at_no_prompt() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let shown_first = vec![r#"focus Some("@3") Some("hi")"#];
        let typed_first = vec!["type /dev/ttys003 hi", r#"focus Some("@3") None"#];
        for (status, want) in [
            (r#""idle""#, &typed_first),
            (r#""busy""#, &typed_first),
            (r#""waiting""#, &shown_first),
            (r#""thinking-hard""#, &shown_first),
        ] {
            claude(&t, &sys, 42, Some("ttys003"), status);
            let o = ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            };
            let p = plan_reach(&c, &on_second(&t), State::Running { pid: 42 }, "feat", &o);
            let second = Recorder::default();
            let runners = Runners::pair(Untouched, &second);
            execute(&c, &p.unwrap(), &runners, &mut Said::default()).unwrap();
            assert_eq!(&second.calls(), want, "{status}");
        }
    }

    /// Typed, then its tab couldn't be brought forward: still delivered, so
    /// it isn't relayed or sent again.
    #[test]
    fn a_message_typed_is_delivered_though_its_tab_then_goes() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        claude(&t, &sys, 42, Some("ttys003"), r#""idle""#);
        sys.answer_ok("osascript", &["-", "/dev/ttys003", "", "hi"], "typed\n");
        let iterm = crate::runner::iterm::Iterm::new(&c.registry.defaults);
        let live = c.live();
        let send = |m| {
            focus(
                &c,
                &iterm,
                "claude",
                live.iter().find(|l| l.pid == 42),
                Some("/dev/ttys003"),
                None,
                m,
            )
            .unwrap()
        };
        assert_eq!(send(Some("hi")), Focused::Yes);
        assert_eq!(send(None), Focused::NotFound);
    }

    #[test]
    fn a_session_resumes_on_the_runner_it_ran_on() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = on_second(&t);
        c.ledger().write(&mut e).unwrap();
        let p = plan_reach(&c, &e, State::Ready, "feat", &ResumeOpts::default()).unwrap();
        assert_eq!(launch(&p).runner, RunnerKind::Second);
        let second = Recorder::default();
        execute(
            &c,
            &p,
            &Runners::pair(Untouched, &second),
            &mut Said::default(),
        )
        .unwrap();
        assert_eq!(second.calls(), ["launch [api] feat"]);
        // The tab it opened, as that runner gives tabs.
        let got = c.ledger().get("feat").unwrap().unwrap();
        assert_eq!(got.record.runner, Some(RunnerKind::Second));
        assert_eq!(got.record.tab(), Some("@7"));
    }

    #[test]
    fn a_tab_is_looked_for_in_what_its_records_runner_shows() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let fake = crate::fake::FakeCodex { sys: &sys };
        fake.running(&[("c1", 40, t.path())]);
        let rec = Record {
            session_id: Some("c1".into()),
            harness: Some("codex".into()),
            ..on_second(&t).record
        };
        let with = |tabs: &[&str]| Tabs {
            tabs: tabs.iter().map(|t| t.to_string()).collect(),
            ..Tabs::default()
        };
        // iTerm shows a tab of the same name: not this session's.
        let elsewhere = Shown(vec![
            (RunnerKind::Iterm, Some(with(&["@3"]))),
            (RunnerKind::Second, Some(with(&[]))),
        ]);
        assert_eq!(tabless(&c, &rec, &c.live(), &elsewhere), Some(40));
        let held = Shown(vec![
            (RunnerKind::Iterm, Some(with(&[]))),
            (RunnerKind::Second, Some(with(&["@3"]))),
        ]);
        assert_eq!(tabless(&c, &rec, &c.live(), &held), None);
        // Its runner can't say: neither can yo.
        let unknown = Shown(vec![(RunnerKind::Iterm, Some(with(&[])))]);
        assert_eq!(tabless(&c, &rec, &c.live(), &unknown), None);
    }

    #[test]
    fn a_session_resumes_on_the_harness_it_started_on() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        e.record.harness = Some("nope".into());
        let o = ResumeOpts::default();
        match plan_reach(&c, &e, State::Ready, "feat", &o) {
            Err(Error::Refused(m)) => {
                assert_eq!(m, "no harness 'nope' (yo has: claude, codex, agy)")
            }
            other => panic!("{other:?}"),
        }
        // No harness recorded: claude, as every record before harnesses were.
        e.record.harness = None;
        let p = plan_reach(&c, &e, State::Ready, "feat", &o).unwrap();
        assert!(launch(&p).argv.command.starts_with("claude"));
    }

    #[test]
    fn a_resumed_agy_worktree_is_trusted_as_it_was_at_launch() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        e.record.harness = Some("agy".into());
        e.record.agent = None;
        let o = ResumeOpts::default();
        let warned = |p: &Plan| {
            p.notes
                .iter()
                .any(|n| matches!(n, Note::Warn(s) if s.starts_with("agy will ask to trust")))
        };
        // A worktree of a repo yo trusts: trusted for this session again,
        // since agy saved nothing at launch.
        let p = plan_reach(&c, &e, State::Ready, "feat", &o).unwrap();
        let wt = e.record.worktree.to_string_lossy().into_owned();
        let real = fs::canonicalize(&e.record.worktree)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut dirs = vec![wt];
        if real != dirs[0] {
            dirs.push(real);
        }
        let trust = serde_json::json!({ "trustedWorkspaces": dirs }).to_string();
        assert_eq!(
            launch(&p).argv.args[..4],
            ["--conversation", ID, "--settings", trust.as_str()]
        );
        assert!(!warned(&p));
        // Made in a guest repo: never, whatever guest this run registered.
        e.record.guest = Some("other/api".into());
        let p = plan_reach(&c, &e, State::Ready, "feat", &o).unwrap();
        assert_eq!(launch(&p).argv.args, ["--conversation", ID]);
        assert!(warned(&p));
        // In place: yo didn't make the folder.
        e.record.guest = None;
        e.record.mode = Some(crate::registry::Mode::Here);
        let p = plan_reach(&c, &e, State::Ready, "feat", &o).unwrap();
        assert_eq!(launch(&p).argv.args, ["--conversation", ID]);
        assert!(warned(&p));
    }

    #[test]
    fn a_resumed_codex_session_keeps_yos_status_line() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        e.record.harness = Some("codex".into());
        e.record.agent = None;
        let p = plan_reach(&c, &e, State::Ready, "feat", &ResumeOpts::default()).unwrap();
        let a = &launch(&p).argv.args;
        assert_eq!(a[0], "resume");
        let i = a
            .iter()
            .position(|x| x.starts_with("tui.status_line=["))
            .unwrap_or_else(|| panic!("{a:?}"));
        assert_eq!(a[i - 1], "-c");
        assert!(i < a.iter().position(|x| x == ID).unwrap(), "{a:?}");
    }

    #[test]
    fn resuming_relaunches_with_its_repo_profile_and_message() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let e = entry(&t);
        let o = ResumeOpts {
            message: Some("keep going".into()),
            model: Some("opus".into()),
            window: WindowChoice::Window,
            // A stopped session opens in a tab all the same.
            background: true,
            via: Via::Auto,
            unattended: false,
        };
        let p = plan_reach(&c, &e, State::Ready, "feat", &o).unwrap();
        let l = launch(&p);
        assert_eq!(l.record, Some(e.key.clone()));
        assert_eq!(l.title, "[api] feat");
        assert_eq!(l.group, "g-api");
        assert_eq!(l.window, WindowChoice::Window);
        // Told where to go, it goes there; else its old tab will do.
        assert!(!l.reuse);
        let anywhere = plan_reach(&c, &e, State::Ready, "feat", &ResumeOpts::default()).unwrap();
        assert!(launch(&anywhere).reuse);
        assert_eq!(
            l.argv.env,
            [("YO_SESSION_KEY".into(), "src__api-worktrees__feat".into())]
        );
        let settings = c.paths.settings().join("p.api.json");
        assert_eq!(
            l.argv.args,
            [
                "--settings",
                &settings.to_string_lossy(),
                "--model",
                "opus",
                "--agent",
                "cindy",
                "--name",
                "feat",
                "--resume",
                ID,
                "keep going"
            ]
        );
        assert!(
            p.notes.iter().any(|n| matches!(n,
            Note::Info(s) if s.starts_with("resuming feat (abcdef12") && s.ends_with(" as cindy")))
        );
        // Resuming never touches trust.
        assert!(!p.actions.iter().any(|a| matches!(a, Action::Prepare(_))));
    }

    #[test]
    fn a_repo_or_profile_that_went_away_is_said_and_skipped() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        e.record.repo = Some("gone".into());
        e.record.profile = Some("nope".into());
        let p = plan_resume(&c, &e, &ResumeOpts::default()).unwrap();
        let warns: Vec<&String> = p
            .notes
            .iter()
            .filter_map(|n| match n {
                Note::Warn(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(warns.len(), 2, "{warns:?}");
        // Filed under its directory now.
        assert!(launch(&p).group == "yo");
        e.record.session_id = None;
        assert!(plan_resume(&c, &e, &ResumeOpts::default()).is_err());
    }

    #[test]
    fn a_guest_is_registered_again_from_its_clone() {
        let t = TempDir::new().unwrap();
        let (mut c, sys) = ctx(&t);
        sys.set_env("YO_CLONE_ROOT", &t.path().join("gh").to_string_lossy());
        let mut c2 = Ctx::load(sys.clone(), t.path()).unwrap();
        std::mem::swap(&mut c, &mut c2);
        fs::create_dir_all(t.path().join("gh/other/x/.git")).unwrap();
        let mut e = entry(&t);
        e.record.repo = Some("x".into());
        e.record.guest = Some("other/x".into());
        ensure_guest(&mut c, &e).unwrap();
        assert_eq!(c.registry.guest.as_deref(), Some("x"));
        // Registered now: nothing to do.
        assert!(ensure_guest(&mut c, &e).unwrap().is_empty());
    }

    #[derive(Default)]
    struct Said(Vec<String>);
    impl Report for Said {
        fn note(&mut self, n: &Note) {
            let (Note::Info(s) | Note::Detail(s) | Note::Warn(s)) = n;
            self.0.push(s.clone());
        }
        fn doing(&mut self, _: &Action) {}
        fn launched(&mut self, _: &LaunchSpec, _: &Launched) {}
    }

    #[test]
    fn focusing_a_running_session() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        sys.add_process(42, "claude", Some("ttys003"));
        sys.add_process(43, "claude", None);
        let p = plan_reach(
            &c,
            &entry(&t),
            State::Running { pid: 42 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Focus { tty: Some(t), message: Some(m), .. }]
            if t == "/dev/ttys003" && m == "hi")
        );
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(said.0, ["dry focus: /dev/ttys003, then type: hi"]);

        // No terminal: says how else to reach it, and that the message didn't go.
        let mut e = entry(&t);
        e.record.remote_control = Some("feat-rc".into());
        let p = plan_reach(
            &c,
            &e,
            State::Running { pid: 43 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "feat is running (pid 43), but not in any iTerm2 tab yo can find;",
                "reach it by Remote Control as feat-rc, or with SendMessage from another session (your message was not delivered);",
                "or end it (kill -HUP 43) and yo resume it",
            ]
        );

        // A Codex session has no SendMessage: ending and resuming it is all.
        let mut e = entry(&t);
        e.record.harness = Some("codex".into());
        let p = plan_reach(
            &c,
            &e,
            State::Running { pid: 43 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "feat is running (pid 43), but not in any iTerm2 tab yo can find (your message was not delivered);",
                "end it (kill -HUP 43) and yo resume it",
            ]
        );
    }

    #[test]
    fn a_background_message_is_typed_without_focusing() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        claude(&t, &sys, 42, Some("ttys003"), r#""idle""#);
        let bg = |message: Option<&str>| ResumeOpts {
            message: message.map(str::to_string),
            background: true,
            ..ResumeOpts::default()
        };
        let p = plan_reach(
            &c,
            &entry(&t),
            State::Running { pid: 42 },
            "feat",
            &bg(Some("hi")),
        )
        .unwrap();
        assert!(matches!(
            &p.actions[..],
            [Action::Focus { background: true, message: Some(m), .. }] if m == "hi"
        ));
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            ["dry type: /dev/ttys003, without bringing it forward: hi"]
        );

        // Typed by the runner, its tab not brought forward.
        let mut said = Said::default();
        execute(&c, &p, &Runners::only(&Typer), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "feat is running (pid 42): typed your message into its tab, without bringing it forward"
            ]
        );

        // With no message there's nothing to type: brought forward as ever.
        let p = plan_reach(
            &c,
            &entry(&t),
            State::Running { pid: 42 },
            "feat",
            &bg(None),
        )
        .unwrap();
        assert!(matches!(
            &p.actions[..],
            [Action::Focus {
                background: false,
                ..
            }]
        ));
    }

    #[test]
    fn a_background_message_never_falls_back_to_the_tab() {
        // Its terminal isn't shown (the tab shows the workgroup's CLI):
        // the tab isn't brought forward, and the message didn't go.
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        claude(&t, &sys, 43, None, r#""idle""#);
        let mut e = entry(&t);
        e.record.tab = Some("pty-W/40".into());
        let p = plan_reach(
            &c,
            &e,
            State::Running { pid: 43 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                background: true,
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        let mut said = Said::default();
        execute(&c, &p, &Runners::only(&Tabbed), &mut said).unwrap();
        assert_eq!(
            said.0[0],
            "feat is running (pid 43), but not in any iTerm2 tab yo can find;"
        );
        assert!(
            said.0[1].ends_with("(your message was not delivered);"),
            "{:?}",
            said.0
        );
    }

    /// A relay's stream-json: one `SendMessage` to `to` with `message`, and
    /// its result.
    fn relayed(to: &str, message: &str, success: bool) -> crate::sys::Output {
        let call = serde_json::json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t1", "name": "SendMessage",
             "input": {"to": to, "message": message}}]}});
        let inner = serde_json::json!({"success": success, "message": "not reachable"}).to_string();
        let result = serde_json::json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": inner}]}]}});
        crate::fake::ok(&format!("{call}\n{result}\n"))
    }

    #[test]
    fn a_claude_session_yo_cant_type_into_gets_the_relay() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        // Running, named, and on no terminal yo can type into.
        let dir = t.path().join(".claude/sessions");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("43.json"),
            format!(
                r#"{{"pid": 43, "sessionId": "{ID}", "cwd": "{}", "name": "feat-cl", "status": "idle"}}"#,
                t.path().join("src/api-worktrees/feat").display()
            ),
        )
        .unwrap();
        sys.add_process(43, "claude", None);
        let e = entry(&t);
        let reach = |st: State, via: Via| {
            plan_reach(
                &c,
                &e,
                st,
                "feat",
                &ResumeOpts {
                    message: Some("hi".into()),
                    via,
                    ..ResumeOpts::default()
                },
            )
        };

        // By default it's typed, and relayed (by its Claude name) only when
        // yo can't find its tab.
        let p = reach(State::Running { pid: 43 }, Via::Auto).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Focus { relay: Some(r), .. }] if *r == to("feat-cl")),
            "{p:?}"
        );
        // Dry runners touch no session: the relay only says what it would.
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "feat is running (pid 43), but not in any iTerm2 tab yo can find, so yo relays your message;",
                "dry relay to feat-cl: hi",
            ]
        );
        let cmd = crate::harness::claude::relay::command(&c, &to("feat-cl"), "hi");
        let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        sys.answer("env", &args, relayed("feat-cl", "hi", true));
        let mut said = Said::default();
        execute(&c, &p, &Runners::only(&Tabbed), &mut said).unwrap();
        assert_eq!(
            said.0[1],
            "delivered to feat-cl with SendMessage, from yo-relay: it reads as another session's message, not yours"
        );
        assert_eq!(sys.calls().last().unwrap().stdin, cmd.stdin);
        // A failed delivery is an error, and says so.
        sys.answer("env", &args, relayed("feat-cl", "hi", false));
        let err = execute(&c, &p, &Runners::only(&Tabbed), &mut Said::default()).unwrap_err();
        assert_eq!(
            err.to_string(),
            "your message was not delivered to feat-cl: SendMessage failed: not reachable"
        );

        // --via=tab: typed or nothing.
        let p = reach(State::Running { pid: 43 }, Via::Tab).unwrap();
        assert!(matches!(
            &p.actions[..],
            [Action::Focus { relay: None, .. }]
        ));
        // --via=relay: only the relay, whatever its tab.
        let p = reach(State::Running { pid: 43 }, Via::Relay).unwrap();
        assert_eq!(
            p.actions,
            [Action::Relay {
                harness: "claude".into(),
                label: "feat".into(),
                to: to("feat-cl"),
                message: "hi".into()
            }]
        );
        // The relay reaches running sessions only.
        let err = reach(State::Ready, Via::Relay).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("feat isn't running, and the relay reaches running sessions only"),
            "{err}"
        );

        // No message, nothing to relay.
        let p = plan_reach(
            &c,
            &e,
            State::Running { pid: 43 },
            "feat",
            &ResumeOpts::default(),
        )
        .unwrap();
        assert!(matches!(
            &p.actions[..],
            [Action::Focus { relay: None, .. }]
        ));
        let session = |pid: u32, name: Option<&str>, status: &str| {
            let name = name.map_or_else(String::new, |n| format!(r#""name": "{n}", "#));
            fs::write(
                dir.join(format!("{pid}.json")),
                format!(
                    r#"{{"pid": {pid}, "sessionId": "{ID}", "cwd": "{}", {name}"status": {status}}}"#,
                    t.path().join("src/api-worktrees/feat").display()
                ),
            )
            .unwrap();
        };
        // Waiting on a prompt: a peer's message waits in its inbox, and
        // can't answer the prompt as a typed Enter could.
        session(
            43,
            Some("feat-cl"),
            r#""waiting", "waitingFor": "permission prompt""#,
        );
        let p = reach(State::Running { pid: 43 }, Via::Relay).unwrap();
        assert!(matches!(&p.actions[..], [Action::Relay { to: r, .. }] if r.name == "feat-cl"));
        // No name to address it by.
        session(43, None, r#""idle""#);
        let err = reach(State::Running { pid: 43 }, Via::Relay).unwrap_err();
        assert_eq!(
            err.to_string(),
            "yo can't tell feat's name, which the relay addresses it by"
        );
        // A name another running session has too could reach either.
        session(43, Some("feat-cl"), r#""idle""#);
        session(44, Some("feat-cl"), r#""idle""#);
        sys.add_process(44, "claude", None);
        let err = reach(State::Running { pid: 43 }, Via::Relay).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("more than one running claude session is named feat-cl"),
            "{err}"
        );
        let p = reach(State::Running { pid: 43 }, Via::Auto).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Focus { relay: None, .. }]),
            "{p:?}"
        );
        // A name no session could have.
        for (name, shown) in [("a\nSession: b", "a\\nSession: b"), ("  ", "  ")] {
            assert_eq!(
                plan_relay("claude", "x", self::to(name), "hi")
                    .unwrap_err()
                    .to_string(),
                format!("'{shown}' can't be a session's name: the relay won't take it")
            );
        }
        assert!(plan_relay("claude", "x", to(&"n".repeat(201)), "hi").is_err());
        assert!(plan_relay("claude", "x", to(&"n".repeat(200)), "hi").is_ok());
    }

    /// A session the relay reaches by `name`, running Claude's default
    /// command.
    fn to(name: &str) -> RelayTo {
        RelayTo {
            name: name.into(),
            command: "claude --permission-mode auto".into(),
        }
    }

    #[test]
    fn the_relay_runs_the_sessions_own_claude_command() {
        let t = TempDir::new().unwrap();
        let h = t.path().display();
        fs::create_dir_all(t.path().join("src/api-worktrees/feat")).unwrap();
        let cfg = t.path().join("c.json");
        fs::write(
            &cfg,
            format!(
                r#"{{"profiles": {{"p": {{"claude": "CLAUDE_CONFIG_DIR=/p claude",
                        "repos": {{"api": {{"path": "{h}/src/api"}}}}}}}}}}"#
            ),
        )
        .unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
        let c = Ctx::load(sys.clone(), t.path()).unwrap();
        let dir = t.path().join(".claude/sessions");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("43.json"),
            format!(
                r#"{{"pid": 43, "sessionId": "{ID}", "cwd": "{}", "name": "feat-cl", "status": "idle"}}"#,
                t.path().join("src/api-worktrees/feat").display()
            ),
        )
        .unwrap();
        sys.add_process(43, "claude", None);
        let mut e = entry(&t);
        c.ledger().write(&mut e).unwrap();
        let o = |via| ResumeOpts {
            message: Some("hi".into()),
            via,
            ..ResumeOpts::default()
        };
        let own = RelayTo {
            name: "feat-cl".into(),
            command: "CLAUDE_CONFIG_DIR=/p claude".into(),
        };
        // Its record's profile's command, so the relay runs in its
        // Claude environment, whichever way it's planned.
        let p = plan_reach(&c, &e, State::Running { pid: 43 }, "feat", &o(Via::Relay)).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Relay { to, .. }] if *to == own),
            "{p:?}"
        );
        let p = plan_reach(&c, &e, State::Running { pid: 43 }, "feat", &o(Via::Auto)).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Focus { relay: Some(r), .. }] if *r == own),
            "{p:?}"
        );
        // Found by its Claude name, as a live session: its record still
        // says how.
        let live = c.live().into_iter().find(|l| l.pid == 43).unwrap();
        let found = crate::resolve::Resolved::Live(Box::new(live));
        let p = plan_relay_to(&c, &found, "feat-cl", "hi").unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Relay { to, .. }] if *to == own),
            "{p:?}"
        );
        // With no record of it, the default command.
        c.ledger().drop(&e.key).unwrap();
        let p = plan_reach(&c, &e, State::Running { pid: 43 }, "feat", &o(Via::Relay)).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Relay { to, .. }] if *to == self::to("feat-cl")),
            "{p:?}"
        );
        // A name yo has no session for: the default command too.
        let p = plan_relay_named(&c, "other", "hi").unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Relay { to, .. }] if *to == self::to("other")),
            "{p:?}"
        );
    }

    #[test]
    fn the_relay_reaches_claude_sessions_only() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let fake = crate::fake::FakeCodex { sys: &sys };
        fake.running(&[("c1", 40, t.path())]);
        sys.add_process(40, "codex", None);
        let mut e = entry(&t);
        e.record.harness = Some("codex".into());
        let o = |via| ResumeOpts {
            message: Some("hi".into()),
            via,
            ..ResumeOpts::default()
        };
        let err =
            plan_reach(&c, &e, State::Running { pid: 40 }, "feat", &o(Via::Relay)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "feat runs on codex, which has no relay: only typing into its tab reaches it"
        );
        let p = plan_reach(&c, &e, State::Running { pid: 40 }, "feat", &o(Via::Auto)).unwrap();
        assert!(
            matches!(&p.actions[..], [Action::Focus { relay: None, .. }]),
            "{p:?}"
        );
    }

    /// A Claude session running as `pid` on terminal `tty`, its session
    /// file's `status` (JSON) as given.
    fn claude(t: &TempDir, sys: &FakeSys, pid: u32, tty: Option<&str>, status: &str) {
        let dir = t.path().join(".claude/sessions");
        fs::create_dir_all(&dir).unwrap();
        let cwd = t.path().join("src/api-worktrees/feat");
        fs::write(
            dir.join(format!("{pid}.json")),
            format!(
                r#"{{"pid": {pid}, "sessionId": "{ID}", "cwd": "{}", "status": {status}}}"#,
                cwd.display()
            ),
        )
        .unwrap();
        sys.add_process(pid, "claude", tty);
    }

    fn bg(c: &Ctx, e: &Entry, pid: u32) -> Result<Plan> {
        plan_reach(
            c,
            e,
            State::Running { pid },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                background: true,
                ..ResumeOpts::default()
            },
        )
    }

    fn typed_in_background(p: &Plan) -> bool {
        match &p.actions[..] {
            [Action::Focus { background, .. }] => *background,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_background_message_is_refused_while_the_session_needs_you() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        claude(
            &t,
            &sys,
            42,
            Some("ttys003"),
            r#""waiting", "waitingFor": "permission prompt""#,
        );
        match bg(&c, &entry(&t), 42) {
            Err(Error::Refused(m)) => assert!(
                m.starts_with("feat is waiting on you (permission prompt), so yo didn't type"),
                "{m}"
            ),
            other => panic!("{other:?}"),
        }
        // Focused, the person sees the prompt: as ever.
        let p = plan_reach(
            &c,
            &entry(&t),
            State::Running { pid: 42 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        assert!(!typed_in_background(&p));
        // Working, it says so when it stops: typed in the background.
        claude(&t, &sys, 42, Some("ttys003"), r#""busy""#);
        assert!(typed_in_background(&bg(&c, &entry(&t), 42).unwrap()));
    }

    #[test]
    fn a_background_message_brings_the_tab_forward_when_yo_cant_tell() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        // A status yo doesn't know.
        claude(&t, &sys, 42, Some("ttys003"), r#""thinking-hard""#);
        let p = bg(&c, &entry(&t), 42).unwrap();
        assert!(!typed_in_background(&p));
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0[0],
            "yo can't tell whether feat is waiting on a prompt, so it types your message with its tab brought forward"
        );
    }

    /// With nobody at the tab (`yo mcp`), what yo can't tell is safe to type
    /// unseen is refused, when it's planned and again just before typing,
    /// rather than typed with the tab brought forward.
    #[test]
    fn unattended_a_message_yo_cant_tell_is_safe_is_refused_not_focused() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let unattended = || {
            plan_reach(
                &c,
                &on_second(&t),
                State::Running { pid: 42 },
                "feat",
                &ResumeOpts {
                    message: Some("y".into()),
                    background: true,
                    unattended: true,
                    ..ResumeOpts::default()
                },
            )
        };
        let refused = "yo can't tell whether feat is waiting on a prompt, so it didn't type your message: \
                       with nobody at its tab, its Enter could answer one";
        claude(&t, &sys, 42, Some("ttys003"), r#""thinking-hard""#);
        match unattended() {
            Err(Error::Refused(m)) => assert_eq!(m, refused),
            other => panic!("{other:?}"),
        }
        // Idle: typed unseen, as for anyone.
        claude(&t, &sys, 42, Some("ttys003"), r#""idle""#);
        let p = unattended().unwrap();
        assert!(typed_in_background(&p));
        // It can't tell any more by the time it types: refused then too,
        // and nothing typed or brought forward.
        claude(&t, &sys, 42, Some("ttys003"), r#""thinking-hard""#);
        let runner = Recorder::default();
        match execute(
            &c,
            &p,
            &Runners::pair(Untouched, &runner),
            &mut Said::default(),
        ) {
            Err(Error::Refused(m)) => assert_eq!(m, refused),
            other => panic!("{other:?}"),
        }
        assert!(runner.calls().is_empty(), "{:?}", runner.calls());
    }

    #[test]
    fn a_working_codex_session_is_known_only_through_yos_approved_hooks() {
        use crate::events::{Event, EventKind};
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        let fake = crate::fake::FakeCodex { sys: &sys };
        let cwd = t.path().join("src/api-worktrees/feat");
        // Its rollout says a turn started: working.
        fake.rollout(
            "2026/11/27",
            ID,
            &cwd,
            "2026-11-27T03:53:30.908Z",
            "cli",
            "Plucky Gary",
        );
        fake.running(&[(ID, 40, &cwd)]);
        let mut e = entry(&t);
        e.record.harness = Some("codex".into());
        let live = c.live();
        assert_eq!(live[0].status, Some(LiveStatus::Working), "{live:?}");

        let cant_tell = |why: &str| {
            let p = bg(&c, &e, 40).unwrap();
            assert!(!typed_in_background(&p));
            assert_eq!(
                p.notes,
                [Note::Info(format!(
                    "yo can't tell whether feat is waiting on a prompt ({why}), so it types your message with its tab brought forward"
                ))]
            );
        };

        // Without yo's hooks, a prompt goes unlogged: can't tell.
        cant_tell("yo's codex hooks aren't installed: yo setup adds them");

        // With them, approved: no prompt logged, so typed in the background.
        let codex = t.path().join(".codex");
        let hook = c.harness("codex").unwrap().global_hook(&*c.sys).unwrap();
        fs::write(&hook.path, hook.with.unwrap()).unwrap();
        // Installed, not approved yet: Codex runs none of them.
        cant_tell("yo's codex hooks aren't approved: yo setup fixes that");
        let file = hook.path;
        let approvals: String = ["session_end", "permission_request"]
            .iter()
            .map(|key| {
                format!(
                    "[hooks.state.\"{}:{key}:0:0\"]\ntrusted_hash = \"x\"\n",
                    file.display()
                )
            })
            .collect();
        fs::write(codex.join("config.toml"), approvals).unwrap();
        assert!(typed_in_background(&bg(&c, &e, 40).unwrap()));

        // Approved but not current (yo moved, say): what they run now
        // might not log a prompt, so none logged can't tell.
        let text = fs::read_to_string(&file).unwrap();
        let exe = c.sys.exe().to_string_lossy().into_owned();
        let stale = || fs::write(&file, text.replace(&exe, "/old/yo")).unwrap();
        stale();
        cant_tell("yo's codex hooks aren't current: yo setup fixes that");
        fs::write(&file, &text).unwrap();
        assert!(typed_in_background(&bg(&c, &e, 40).unwrap()));

        // A log yo can't read could hold a prompt: can't tell.
        let unreadable = c.paths.events().join("2026-11-26.jsonl");
        fs::create_dir_all(&unreadable).unwrap();
        cant_tell("yo couldn't read its event log");
        fs::remove_dir(&unreadable).unwrap();
        assert!(typed_in_background(&bg(&c, &e, 40).unwrap()));

        // Its hook logged a prompt after it last wrote: refused.
        EventLog::new(&*c.sys, &c.paths)
            .append(&Event {
                v: 1,
                ts: live[0].updated_at + 1,
                machine: crate::machine::MachineId("m".into()),
                harness: Some("codex".into()),
                session: Some(ID.into()),
                key: None,
                kind: EventKind::NeedsInput {
                    why: "permission_prompt".into(),
                },
            })
            .unwrap();
        let refused = || match bg(&c, &e, 40) {
            Err(Error::Refused(m)) => assert!(
                m.starts_with("feat is waiting on you (permission prompt)"),
                "{m}"
            ),
            other => panic!("{other:?}"),
        };
        refused();

        // yo's hooks out of date (yo moved, say), the prompt they logged
        // still counts, as yo sessions shows it: one rule for both.
        stale();
        let now = c.harness("codex").unwrap().global_hook(&*c.sys).unwrap();
        assert!(now.installed.is_some() && !now.current);
        refused();
        let all =
            crate::status::statuses(&c, std::slice::from_ref(&e), &c.live(), &Shown::default());
        assert_eq!(all[0].state, crate::status::Status::NeedsYou);

        // Another day of the log yo can't read hides only what was logged
        // there: the prompt logged on a day it can read (today's) still
        // counts.
        fs::create_dir_all(c.paths.events().join("2026-11-25.jsonl")).unwrap();
        refused();
        let all =
            crate::status::statuses(&c, std::slice::from_ref(&e), &c.live(), &Shown::default());
        assert_eq!(all[0].state, crate::status::Status::NeedsYou);
    }

    #[test]
    fn a_background_message_is_checked_again_just_before_its_typed() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        claude(&t, &sys, 42, Some("ttys003"), r#""idle""#);
        let p = bg(&c, &entry(&t), 42).unwrap();
        assert!(typed_in_background(&p));

        // At a prompt by the time it's typed: refused, nothing typed.
        claude(
            &t,
            &sys,
            42,
            Some("ttys003"),
            r#""waiting", "waitingFor": "permission prompt""#,
        );
        let mut said = Said::default();
        match execute(&c, &p, &Runners::only(&Typer), &mut said) {
            Err(Error::Refused(m)) => assert!(m.starts_with("feat is waiting on you"), "{m}"),
            other => panic!("{other:?} {:?}", said.0),
        }
        assert!(said.0.is_empty(), "{:?}", said.0);

        // yo can't tell by then: its tab is brought forward.
        claude(&t, &sys, 42, Some("ttys003"), r#""thinking-hard""#);
        let mut said = Said::default();
        execute(&c, &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "yo can't tell whether feat is waiting on a prompt, so it types your message with its tab brought forward",
                "dry focus: /dev/ttys003, then type: hi",
            ]
        );
    }

    /// Types into any terminal; focusing fails the test.
    struct Typer;

    impl crate::runner::Runner for Typer {
        fn kind(&self) -> crate::runner::RunnerKind {
            crate::runner::RunnerKind::Iterm
        }
        fn launch(&self, _: &dyn crate::sys::Sys, _: &LaunchSpec) -> Result<Launched> {
            unreachable!("nothing to launch")
        }
        fn focus(
            &self,
            _: &dyn crate::sys::Sys,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
        ) -> Result<crate::runner::Focused> {
            panic!("a background message brought its tab forward")
        }
        fn type_line(&self, _: &dyn crate::sys::Sys, tty: &str, clear: &str, line: &str) -> Typed {
            assert_eq!((tty, clear, line), ("/dev/ttys003", "", "hi"));
            Typed::Yes
        }
        fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
            true
        }
        fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
            true
        }
    }

    /// Opens tabs as `pty-W/40`, and finds a session only by its tab.
    struct Tabbed;

    impl crate::runner::Runner for Tabbed {
        fn kind(&self) -> crate::runner::RunnerKind {
            crate::runner::RunnerKind::Iterm
        }
        fn launch(&self, _: &dyn crate::sys::Sys, _: &LaunchSpec) -> Result<Launched> {
            Ok(Launched::Opened {
                opened: "tab".into(),
                warnings: vec![],
                tab: Some("pty-W/40".into()),
            })
        }
        fn focus(
            &self,
            _: &dyn crate::sys::Sys,
            _: &str,
            tab: Option<&str>,
            _: Option<&str>,
        ) -> Result<crate::runner::Focused> {
            Ok(if tab == Some("pty-W/40") {
                crate::runner::Focused::TabOnly
            } else {
                crate::runner::Focused::NotFound
            })
        }
        fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
            true
        }
        fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
            true
        }
    }

    #[test]
    fn a_live_session_is_reached_through_its_record_or_the_runner_showing_it() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        sys.add_process(42, "claude", Some("ttys003"));
        let l = LiveSession {
            harness: "claude".into(),
            id: ID.into(),
            pid: 42,
            cwd: t.path().into(),
            name: Some("feat".into()),
            updated_at: 0,
            status: None,
            status_since: None,
            shared: None,
            background: None,
            context_pct: None,
            focus: Default::default(),
        };
        let mut e = entry(&t);
        e.record.runner = Some(RunnerKind::Second);
        e.record.tab = Some("@3".into());
        let entries = vec![e];
        let w = where_live(&c, &entries, &l, || panic!("asked the runners"));
        assert_eq!((w.runner, w.tab), (RunnerKind::Second, Some("@3")));
        // No record has its id: the runner listing its terminal.
        let shown = || {
            Shown(vec![
                (RunnerKind::Iterm, Some(Tabs::default())),
                (
                    RunnerKind::Second,
                    Some(Tabs {
                        ttys: vec!["/dev/ttys003".into()],
                        ..Tabs::default()
                    }),
                ),
            ])
        };
        let w = where_live(&c, &[], &l, shown);
        assert_eq!((w.runner, w.tab), (RunnerKind::Second, None));
        // Shown nowhere: iTerm's, as for a record naming none.
        let w = where_live(&c, &[], &l, Shown::default);
        assert_eq!(w.runner, RunnerKind::Iterm);
    }

    /// A tmux-like runner with no client attached.
    struct Unshown;

    impl crate::runner::Runner for Unshown {
        fn kind(&self) -> crate::runner::RunnerKind {
            crate::runner::RunnerKind::Second
        }
        fn launch(&self, _: &dyn crate::sys::Sys, _: &LaunchSpec) -> Result<Launched> {
            unreachable!("nothing to launch")
        }
        fn focus(
            &self,
            _: &dyn crate::sys::Sys,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
        ) -> Result<crate::runner::Focused> {
            Ok(crate::runner::Focused::NoClient {
                attach: "tmux attach -t yo".into(),
            })
        }
        fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
            true
        }
        fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
            true
        }
    }

    #[test]
    fn with_nothing_to_show_it_says_how_to_see_it() {
        let t = TempDir::new().unwrap();
        let (c, sys) = ctx(&t);
        sys.add_process(42, "claude", Some("ttys003"));
        let mut e = entry(&t);
        e.record.runner = Some(crate::runner::RunnerKind::Second);
        let p = plan_reach(
            &c,
            &e,
            State::Running { pid: 42 },
            "feat",
            &ResumeOpts {
                message: Some("hi".into()),
                ..ResumeOpts::default()
            },
        )
        .unwrap();
        let mut said = Said::default();
        execute(&c, &p, &Runners::only(Unshown), &mut said).unwrap();
        assert_eq!(
            said.0,
            [
                "feat is running (pid 42): selected its second window and typed your message, but no client is attached to show it",
                "see it with: tmux attach -t yo",
            ]
        );
    }

    #[test]
    fn a_launch_records_the_tab_it_opened() {
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        c.ledger().write(&mut e).unwrap();
        let p = plan_reach(&c, &e, State::Ready, "feat", &ResumeOpts::default()).unwrap();
        execute(&c, &p, &Runners::only(&Tabbed), &mut Said::default()).unwrap();
        let got = c.ledger().get("feat").unwrap().unwrap();
        assert_eq!(got.record.tab(), Some("pty-W/40"));
    }

    #[test]
    fn a_running_session_is_reached_by_its_recorded_tab() {
        // Its tab shows the workgroup's CLI: brought forward, nothing typed.
        let t = TempDir::new().unwrap();
        let (c, _) = ctx(&t);
        let mut e = entry(&t);
        e.record.tab = Some("pty-W/40".into());
        for (message, last) in [
            (None, "switch it to the chat"),
            (
                Some("hi".to_string()),
                "switch it to the chat; your message was not typed",
            ),
        ] {
            let p = plan_reach(
                &c,
                &e,
                State::Running { pid: 43 },
                "feat",
                &ResumeOpts {
                    message,
                    ..ResumeOpts::default()
                },
            )
            .unwrap();
            let mut said = Said::default();
            execute(&c, &p, &Runners::only(&Tabbed), &mut said).unwrap();
            assert_eq!(
                said.0,
                [
                    "feat is running (pid 43): brought its tab forward, which is showing something else (iTerm's CLI view)",
                    last,
                ]
            );
        }
    }
}
