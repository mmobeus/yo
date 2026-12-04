//! The event log: JSON lines in `$XDG_STATE_HOME/yo/events/`, one file per
//! UTC day, appended to by the harness's hooks ([`hook`]) and status line
//! ([`usage`]). What a session was last doing ([`Focus`]) is read back from
//! it.
//!
//! It holds prompt and tool text, so it's private (`0700`, `0600`), the
//! text is cut short, `defaults.eventText` turns it off, and days older
//! than [`KEEP_DAYS`] are deleted. The hook also raises a notification when
//! a session needs a person, unless `defaults.notify` is off.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::harness::{Harness, IdPolicy, Launch};
use crate::ledger::{HookEvent, Ledger};
use crate::machine::MachineId;
use crate::paths::Paths;
use crate::sys::Sys;
use crate::{harness, naming};

/// The schema version every event carries.
const VERSION: u32 = 1;
/// How many days of events are kept, today's included.
const KEEP_DAYS: i64 = 14;
/// The longest prompt or tool summary kept, in characters.
pub(crate) const TEXT: usize = 200;
/// The longest of the other words kept (a tool's name, a reason).
pub(crate) const WORD: usize = 80;

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    /// Unix milliseconds.
    pub ts: i64,
    pub machine: MachineId,
    pub harness: Option<String>,
    /// The harness's session id.
    pub session: Option<String>,
    /// The ledger key, for a session yo launched (`YO_SESSION_KEY`).
    pub key: Option<String>,
    #[serde(flatten)]
    pub kind: EventKind,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    SessionStart {
        cwd: PathBuf,
        source: String,
    },
    SessionEnd {
        reason: String,
    },
    /// Empty when event text is off.
    Prompt {
        text: String,
    },
    /// `summary` is empty when event text is off.
    ToolUsed {
        tool: String,
        summary: String,
    },
    /// It asked for a person (a permission prompt, a question).
    NeedsInput {
        why: String,
    },
    /// Done with its turn.
    Idle,
    /// What it has spent (US dollars, its own estimate, a running total) and
    /// how full its context is, where it says.
    Usage {
        cost_usd: Option<f64>,
        context_pct: Option<f32>,
    },
    /// A message between sessions, as one end saw it: the session that
    /// logged it sent it (`dir: sent`) or received it. A received one's
    /// `from` is only what its text claims ([`crate::messages`] says when
    /// it's confirmed). A name yo doesn't know is empty: the hook knows
    /// its own session's name only from the ledger, or from what Claude
    /// tells it; yo's own sends from a shell are from nobody's session.
    Message {
        dir: Dir,
        from: String,
        to: String,
        /// Empty when event text is off.
        text: String,
        via: Via,
        /// Whether it went: a received one did.
        #[serde(default = "yes")]
        ok: bool,
    },
}

fn yes() -> bool {
    true
}

/// Which end of a message logged it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dir {
    Sent,
    Received,
}

/// How a message went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// A session's own message to another (Claude's `SendMessage`).
    Peer,
    /// yo typed it into the session's terminal.
    Typed,
    /// yo sent it through a background session's own way in (Codex's
    /// app-server).
    Background,
    /// yo sent it through the relay ([`crate::harness::Harness::relay`]).
    Relay,
}

impl Via {
    pub fn name(self) -> &'static str {
        match self {
            Via::Peer => "peer",
            Via::Typed => "typed",
            Via::Background => "background",
            Via::Relay => "relay",
        }
    }
}

impl EventKind {
    /// As it's written: each string one printable line and cut short, and
    /// without prompt or tool text unless `keep_text`.
    fn tidied(self, keep_text: bool) -> EventKind {
        let text = |s: String| {
            if keep_text {
                clean(&s, TEXT)
            } else {
                String::new()
            }
        };
        match self {
            EventKind::SessionStart { cwd, source } => EventKind::SessionStart {
                cwd,
                source: clean(&source, WORD),
            },
            EventKind::SessionEnd { reason } => EventKind::SessionEnd {
                reason: clean(&reason, WORD),
            },
            EventKind::Prompt { text: t } => EventKind::Prompt { text: text(t) },
            EventKind::ToolUsed { tool, summary } => EventKind::ToolUsed {
                tool: clean(&tool, WORD),
                summary: text(summary),
            },
            EventKind::NeedsInput { why } => EventKind::NeedsInput {
                why: clean(&why, WORD),
            },
            EventKind::Idle => EventKind::Idle,
            usage @ EventKind::Usage { .. } => usage,
            EventKind::Message {
                dir,
                from,
                to,
                text: t,
                via,
                ok,
            } => EventKind::Message {
                dir,
                from: clean(&from, WORD),
                to: clean(&to, WORD),
                text: text(t),
                via,
                ok,
            },
        }
    }
}

/// `s` as one line that's safe to print, of at most `max` characters (the
/// last an `…` when it was cut): runs of spaces, newlines and control
/// characters become one space, and characters that reorder or hide text
/// are dropped.
pub fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut len = 0;
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() || c.is_control() {
            space = len > 0;
            continue;
        }
        if matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            continue;
        }
        if space {
            out.push(' ');
            len += 1;
            space = false;
        }
        out.push(c);
        len += 1;
        if len > max {
            break;
        }
    }
    if len > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    out
}

/// What a setting that's on unless turned off says (`defaults.eventText`,
/// `defaults.notify`, or their variables): `None` for a value that's
/// neither yes nor no. A JSON boolean in the config arrives as `True` or
/// `False` ([`crate::config::Text`]).
pub fn on_unless_off(value: Option<&str>) -> Option<bool> {
    match value {
        None | Some("" | "true" | "True") => Some(true),
        Some("false" | "False") => Some(false),
        Some(_) => None,
    }
}

/// Whether a session needing a person raises a notification
/// (`defaults.notify`, `YO_NOTIFY`), by the hook's rule: `yo app` goes by
/// it too.
pub fn notifies(sys: &dyn Sys, paths: &Paths) -> bool {
    Settings::load(sys, paths).notify
}

/// The settings the hook goes by, which it reads alone of the config.
struct Settings {
    /// Whether to keep prompt and tool text.
    text: bool,
    /// Whether to raise a notification when a session needs a person.
    notify: bool,
}

impl Settings {
    /// A config that can't be read, or a value that isn't one, is off:
    /// no text, no notification.
    fn load(sys: &dyn Sys, paths: &Paths) -> Settings {
        let Ok(cfg) = Config::load(&paths.config) else {
            return Settings {
                text: false,
                notify: false,
            };
        };
        let d = cfg.map(|c| c.defaults).unwrap_or_default();
        let on = |var: &str, file: Option<crate::config::Text>| {
            on_unless_off(sys.env(var).or(file.map(|t| t.0)).as_deref()) == Some(true)
        };
        Settings {
            text: on("YO_EVENT_TEXT", d.event_text),
            notify: on("YO_NOTIFY", d.notify),
        }
    }
}

/// `yo _hook [HARNESS]`: a harness's hook, with its payload. Updates the
/// ledger for a start or an end, and logs the event. For a permission
/// prompt in a session of yo's, asks the app, if it runs, and gives its
/// answer: what the hook prints (see [`crate::approvals`]). It never fails,
/// and waits only there, bounded: a hook must not get in a session's way.
/// Without a harness named, the first whose payload it is.
pub fn hook(sys: Arc<dyn Sys>, harness: Option<&str>, payload: &str) -> Hooked {
    let paths = Paths::new(&*sys);
    for h in harness::all() {
        if !h.capabilities().ledger_hooks || harness.is_some_and(|n| n != h.name()) {
            continue;
        }
        let ledger = h.hook_event(payload);
        let logged = h.log_event(payload);
        let asked = h.permission_request(payload);
        if ledger.is_none() && logged.is_none() && asked.is_none() {
            continue;
        }
        // Looked up before the ledger changes, for the notification.
        let session = logged
            .as_ref()
            .map(|(session, _)| session.as_str())
            .or(asked.as_ref().map(|p| p.session.as_str()));
        let entry = session.and_then(|s| yo_entry(&sys, &paths, &*h, s));
        let rec = entry.as_ref().map(|e| e.record.clone());
        if let Some(ev) = ledger
            && ends_its_launch(&sys, &paths, &*h, &ev)
        {
            Ledger::new(sys.clone(), paths.clone()).hook(&ev);
        }
        // A harness whose hooks run for every one of its sessions (Codex's)
        // logs only yo's: a session's own events, and a notification, are
        // yo's business only when yo runs it.
        if let Some((session, mut kind)) = logged
            && (rec.is_some() || !h.hooks_every_session())
        {
            // A message's own end, where the harness didn't name it: the
            // session's yo name.
            if let EventKind::Message { dir, from, to, .. } = &mut kind {
                let own = if *dir == Dir::Sent { from } else { to };
                if own.is_empty()
                    && let Some(name) = rec.as_ref().and_then(|r| r.name.clone())
                {
                    *own = name;
                }
            }
            let settings = Settings::load(&*sys, &paths);
            // While `yo app` runs it notifies, so there's one per event.
            if let (EventKind::NeedsInput { why }, true) = (&kind, settings.notify)
                && !crate::approvals::app_runs(&*sys, &paths)
            {
                notify(&*sys, rec.as_ref(), why);
            }
            record(&*sys, &paths, h.name(), session, kind, &settings);
        }
        // Only a session of yo's goes to the app, and only where waiting
        // hides no prompt.
        let (Some(p), Some(e)) = (asked, entry) else {
            return Hooked::default();
        };
        if !h.waits_for_app(&e.record) {
            return Hooked::default();
        }
        return ask_app(&*sys, &paths, &*h, &e, p);
    }
    Hooked::default()
}

/// What a hook gives back: what to print (the app's decision, for a
/// permission prompt), and why the app gave none, when something's wrong.
/// The rest of what it does is in the ledger and the log.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Hooked {
    /// For the hook's stdout, which the harness reads.
    pub print: Option<String>,
    /// For its stderr, which the harness keeps out of the session.
    pub warning: Option<String>,
}

/// Asks the app about prompt `p` from session `e`: the decision to print,
/// if it gave one.
fn ask_app(
    sys: &dyn Sys,
    paths: &Paths,
    h: &dyn Harness,
    e: &crate::ledger::Entry,
    p: harness::Permission,
) -> Hooked {
    let ask = yo_proto::approval::Ask {
        id: sys.new_session_id(),
        key: e.key.0.clone(),
        name: e.record.name.clone(),
        harness: h.name().to_string(),
        tool: p.tool,
        input: p.input,
        cwd: p.cwd,
        shown_elsewhere: h.prompt_beside_hook(),
    };
    match crate::approvals::ask(sys, paths, &ask, crate::approvals::WAIT) {
        Ok(allow) => Hooked {
            print: Some(crate::approvals::decision(allow)),
            warning: None,
        },
        Err(crate::approvals::NoAnswer::NoApp) => Hooked::default(),
        Err(crate::approvals::NoAnswer::Failed(why)) => Hooked {
            print: None,
            warning: Some(format!("yo: no answer from the app: {why}")),
        },
    }
}

/// Whether the ledger hears of `ev`. A deliberate end gives the record
/// `YO_SESSION_KEY` names its id when it has none yet ([`Ledger::hook`]),
/// so an end counts only when [`its_launch`] says it's that launch's own.
fn ends_its_launch(sys: &Arc<dyn Sys>, paths: &Paths, h: &dyn Harness, ev: &HookEvent) -> bool {
    let HookEvent::End { id, .. } = ev else {
        return true;
    };
    let Some(key) = harness::session_key(&**sys) else {
        return true;
    };
    let all = Ledger::new(sys.clone(), paths.clone()).all();
    let Some(rec) = all.iter().find(|e| e.key.0 == key) else {
        return true;
    };
    its_launch(sys, h, &all, &rec.record, id)
}

/// Whether session `id`, with the key of the record `rec`, may be that
/// launch's own. Another session started inside a yo session (a `codex
/// exec`) inherits its key. Once `rec` has an id, that tells them apart;
/// before, for a harness that reports its ids, only the session
/// [`Harness::reported_id`] finds, by the codename yo told it, is the
/// launch's. A record with no codename has nothing to tie a session to.
fn its_launch(
    sys: &Arc<dyn Sys>,
    h: &dyn Harness,
    all: &[crate::ledger::Entry],
    rec: &crate::ledger::Record,
    id: &str,
) -> bool {
    if h.ids() != IdPolicy::Reported || rec.id().is_some() {
        return true;
    }
    let (Some(since), Some(codename)) = (rec.created_at, rec.codename.as_deref()) else {
        return false;
    };
    let taken: Vec<String> = all
        .iter()
        .filter_map(|e| e.record.id().map(str::to_string))
        .collect();
    let launch = Launch {
        dir: &rec.worktree,
        since,
        codename,
    };
    h.reported_id(&**sys, &launch, &taken).as_deref() == Some(id)
}

/// The ledger entry of the session the hook runs for: the one
/// `YO_SESSION_KEY` names, else the one with id `session`. For a harness
/// whose hooks run for every session, the record the key names counts only
/// when `session` is its launch's own: its id, or, before it has one, the
/// session [`its_launch`] finds.
fn yo_entry(
    sys: &Arc<dyn Sys>,
    paths: &Paths,
    h: &dyn Harness,
    session: &str,
) -> Option<crate::ledger::Entry> {
    let all = Ledger::new(sys.clone(), paths.clone()).all();
    let Some(key) = harness::session_key(&**sys) else {
        return all.into_iter().find(|e| e.record.id() == Some(session));
    };
    let e = all.iter().find(|e| e.key.0 == key)?;
    let rec = &e.record;
    let strict = h.hooks_every_session();
    let yours = !strict
        || match rec.id() {
            Some(id) => id == session,
            None => its_launch(sys, h, &all, rec, session),
        };
    yours.then(|| e.clone())
}

/// `yo _usage`: a harness's status line input, logged as what the session
/// has used. Like [`hook`], it never fails.
pub fn usage(sys: &dyn Sys, payload: &str) {
    let found = harness::all()
        .iter()
        .find_map(|h| Some((h.name().to_string(), h.usage_event(payload)?)));
    if let Some((harness, (session, kind))) = found {
        let paths = Paths::new(sys);
        let settings = Settings::load(sys, &paths);
        record(sys, &paths, &harness, session, kind, &settings);
    }
}

/// The notification AppleScript, its title and text in `argv`, never in
/// the script.
const NOTIFY: &str = "on run argv\n\
    display notification (item 2 of argv) with title (item 1 of argv)\n\
    end run\n";

/// How long `notify-send` may take: with no notification service to
/// answer it, it can wait, and the hook mustn't.
const NOTIFY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// A notification that a session needs a person, for `why`: its yo name
/// and title from its ledger record `rec`, where it has one, and no prompt
/// text. On macOS through `osascript`; elsewhere through `notify-send`
/// (libnotify). Best effort: where it isn't installed, nothing.
fn notify(sys: &dyn Sys, rec: Option<&crate::ledger::Record>, why: &str) {
    let field = |f: fn(&crate::ledger::Record) -> &Option<String>| {
        rec.and_then(|r| f(r).as_deref())
            .map(|s| clean(s, WORD))
            .filter(|s| !s.is_empty())
    };
    let title = match field(|r| &r.name) {
        Some(name) => format!("yo: {name} needs you"),
        None => "yo: a session needs you".to_string(),
    };
    let mut body = clean(&why.replace('_', " "), WORD);
    if let Some(t) = field(|r| &r.title) {
        body = format!("{body} · {t}");
    }
    let spec = if sys.os() == "macos" {
        crate::sys::CommandSpec {
            stdin: Some(NOTIFY.as_bytes().to_vec()),
            ..crate::sys::CommandSpec::new("osascript").args(["-".to_string(), title, body])
        }
    } else {
        // The body may be rendered as markup (the notification spec's
        // `body-markup`), so a title from an issue or PR could plant a link
        // or image: it's escaped. The summary is plain text in the spec,
        // where escaping would show as `&amp;`.
        crate::sys::CommandSpec::new("notify-send")
            .args([
                "--app-name=yo".to_string(),
                "--".to_string(),
                title,
                escape_markup(&body),
            ])
            .timeout(NOTIFY_WAIT)
    };
    let _ = sys.cmd().run(&spec);
}

/// `s` with `&`, `<` and `>` escaped, for a notification body that may be
/// rendered as markup.
fn escape_markup(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// yo's own delivery of `text` to the session `to` (its yo name), `via`
/// how it went, logged as a message sent from the session yo runs in, by
/// its yo name, or from nobody's (a shell). Only a delivery that happened:
/// a dry run's or a failed one isn't. Best effort, as the hook is.
pub fn delivered(ctx: &crate::Ctx, to: &str, via: Via, text: &str) {
    let sys = &*ctx.sys;
    let own = ctx
        .own_session_of()
        .map(|(h, id)| (h.name().to_string(), id));
    let key = harness::session_key(sys);
    let all = ctx.ledger().all();
    let by_id = own
        .as_ref()
        .and_then(|(_, id)| all.iter().find(|e| e.record.id() == Some(id.as_str())));
    let by_key = || {
        all.iter()
            .find(|e| key.as_deref() == Some(e.key.0.as_str()))
    };
    let from = by_id
        .or_else(by_key)
        .and_then(|e| e.record.name.clone())
        .unwrap_or_default();
    let (harness, session) = own.unzip();
    let kind = EventKind::Message {
        dir: Dir::Sent,
        from,
        to: to.to_string(),
        text: text.to_string(),
        via,
        ok: true,
    };
    let settings = Settings::load(sys, &ctx.paths);
    write(sys, &ctx.paths, harness, session, kind, &settings);
}

/// Adds one event to the log, from a harness's session. Best effort.
fn record(
    sys: &dyn Sys,
    paths: &Paths,
    harness: &str,
    session: String,
    kind: EventKind,
    settings: &Settings,
) {
    write(
        sys,
        paths,
        Some(harness.to_string()),
        Some(session),
        kind,
        settings,
    );
}

/// Adds one event to the log. Best effort.
fn write(
    sys: &dyn Sys,
    paths: &Paths,
    harness: Option<String>,
    session: Option<String>,
    kind: EventKind,
    settings: &Settings,
) {
    let log = EventLog::new(sys, paths);
    let _ = MachineId::get(sys, paths).and_then(|machine| {
        log.append(&Event {
            v: VERSION,
            ts: log.now_ms(),
            machine,
            harness,
            session,
            key: harness::session_key(sys),
            kind: kind.tidied(settings.text),
        })
    });
}

/// What a session was last doing, from its events.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Focus {
    pub prompt: Option<String>,
    pub tool: Option<String>,
    pub tool_summary: Option<String>,
    pub cost_usd: Option<f64>,
    pub context_pct: Option<f32>,
    /// Its latest event (unix seconds), usage aside: a status line runs for
    /// more than the session doing something.
    pub activity: Option<i64>,
    prompt_ts: i64,
    tool_ts: i64,
    usage_ts: i64,
}

impl Focus {
    /// Takes in one of the session's events, in any order (hooks that run
    /// at once can write out of turn).
    pub fn apply(&mut self, ev: &Event) {
        if !matches!(ev.kind, EventKind::Usage { .. }) {
            self.activity = self.activity.max(Some(ev.ts.div_euclid(1000)));
        }
        // The log is a file anyone could edit: clean again for printing.
        let some = |s: &str, max| Some(clean(s, max)).filter(|s| !s.is_empty());
        match &ev.kind {
            EventKind::Prompt { text } if ev.ts >= self.prompt_ts => {
                self.prompt_ts = ev.ts;
                self.prompt = some(text, TEXT);
            }
            EventKind::ToolUsed { tool, summary } if ev.ts >= self.tool_ts => {
                self.tool_ts = ev.ts;
                self.tool = some(tool, WORD);
                self.tool_summary = some(summary, TEXT);
            }
            EventKind::Usage {
                cost_usd,
                context_pct,
            } if ev.ts >= self.usage_ts => {
                self.usage_ts = ev.ts;
                // One it doesn't say this time keeps what it last said.
                self.cost_usd = cost_usd.or(self.cost_usd);
                self.context_pct = context_pct.or(self.context_pct);
            }
            _ => {}
        }
    }
}

/// The log's files.
pub struct EventLog<'a> {
    sys: &'a dyn Sys,
    dir: PathBuf,
}

impl<'a> EventLog<'a> {
    pub fn new(sys: &'a dyn Sys, paths: &Paths) -> Self {
        EventLog {
            sys,
            dir: paths.events(),
        }
    }

    fn now_ms(&self) -> i64 {
        self.sys
            .now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    /// The name of the file for the day `ago` days before today.
    fn day(&self, ago: i64) -> String {
        let (y, m, d) = naming::civil(self.sys.unix_now().div_euclid(86_400) - ago);
        format!("{y:04}-{m:02}-{d:02}.jsonl")
    }

    /// Adds an event to its day's file, one line, under an advisory lock.
    /// A lock that stays taken is not waited on for long: the line goes in
    /// anyway, as one append. The first event of a day prunes old days.
    pub fn append(&self, ev: &Event) -> Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|e| Error::io(&self.dir, e))?;
        let path = self.dir.join(self.day(0));
        let new = !path.exists();
        let mut line = serde_json::to_vec(ev).map_err(|e| Error::Setting(e.to_string()))?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        for _ in 0..20 {
            match file.try_lock() {
                Err(TryLockError::WouldBlock) => self.sys.sleep(Duration::from_millis(10)),
                _ => break,
            }
        }
        file.write_all(&line).map_err(|e| Error::io(&path, e))?;
        if new {
            self.prune();
        }
        Ok(())
    }

    /// The log's day files, oldest first: only names yo writes. No log yet
    /// has none.
    fn days(&self) -> Result<Vec<(String, PathBuf)>> {
        let rd = match fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(&self.dir, e)),
        };
        let mut days: Vec<(String, PathBuf)> = rd
            .filter_map(|e| e.ok())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(name, _)| is_day(name))
            .collect();
        days.sort();
        Ok(days)
    }

    /// Deletes the days that are no longer kept. Best effort.
    pub fn prune(&self) {
        let oldest = self.day(KEEP_DAYS - 1);
        for (name, path) in self.days().unwrap_or_default() {
            if name < oldest {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Every event of the days kept, as written. A line that isn't one
    /// (cut short, or a newer yo's kind) is skipped.
    /// A day file that can't be read is skipped too.
    pub fn each(&self, f: impl FnMut(Event)) {
        let _ = self.try_each(f);
    }

    /// [`each`](Self::each), and whether every day file could be read:
    /// the first that couldn't, after the rest are read.
    fn try_each(&self, mut f: impl FnMut(Event)) -> Result<()> {
        let oldest = self.day(KEEP_DAYS - 1);
        let mut failed = None;
        for (name, path) in self.days()? {
            if name >= oldest
                && let Err(e) = read_lines(&path, &mut f)
            {
                failed.get_or_insert(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// What each of `sessions` (harness, session id) was last doing, for
    /// those with any event.
    pub fn focus(&self, sessions: &[(&str, &str)]) -> HashMap<(String, String), Focus> {
        let mut want: HashMap<(String, String), Focus> = sessions
            .iter()
            .map(|(h, s)| ((h.to_string(), s.to_string()), Focus::default()))
            .collect();
        if want.is_empty() {
            return want;
        }
        self.each(|ev| {
            if let (Some(h), Some(s)) = (&ev.harness, &ev.session)
                && let Some(focus) = want.get_mut(&(h.clone(), s.clone()))
            {
                focus.apply(&ev);
            }
        });
        want.retain(|_, f| *f != Focus::default());
        want
    }

    /// When each of `sessions` (harness, session id) last asked for a person
    /// (unix ms), and why, for those that have, from every day file that
    /// could be read; and whether that was all of them, since a prompt
    /// logged in one that couldn't would go unseen.
    pub fn needs_input(&self, sessions: &[(&str, &str)]) -> NeedsInput {
        let mut found = NeedsInput {
            asked: HashMap::new(),
            complete: true,
        };
        if sessions.is_empty() {
            return found;
        }
        let asked = &mut found.asked;
        let read = self.try_each(|ev| {
            let (Some(h), Some(s), EventKind::NeedsInput { why }) =
                (&ev.harness, &ev.session, &ev.kind)
            else {
                return;
            };
            if !sessions.iter().any(|(wh, ws)| wh == h && ws == s) {
                return;
            }
            let k = (h.clone(), s.clone());
            if asked.get(&k).is_none_or(|(ts, _)| ev.ts >= *ts) {
                asked.insert(k, (ev.ts, clean(why, WORD)));
            }
        });
        found.complete = read.is_ok();
        found
    }
}

/// [`EventLog::needs_input`]'s.
#[derive(Debug)]
pub struct NeedsInput {
    /// (harness, session id) to when (unix ms) it last asked, and why.
    pub asked: HashMap<(String, String), (i64, String)>,
    /// Whether every day file was read. A prompt found counts either way;
    /// none found says there was none only if this is true.
    pub complete: bool,
}

/// A file pruned since the log was listed has nothing to read.
fn read_lines(path: &Path, f: &mut impl FnMut(Event)) -> Result<()> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(Error::io(path, e)),
    };
    for line in bytes.split(|b| *b == b'\n') {
        if let Ok(ev) = serde_json::from_slice(line) {
            f(ev);
        }
    }
    Ok(())
}

/// `YYYY-MM-DD.jsonl`
fn is_day(name: &str) -> bool {
    name.strip_suffix(".jsonl").is_some_and(|d| {
        d.len() == 10
            && d.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
    })
}

#[cfg(test)]
mod tests;
