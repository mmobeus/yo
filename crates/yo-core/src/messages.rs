//! The message timeline (`yo messages`): the messages between sessions in
//! the event log, one each, oldest first.
//!
//! A message can be logged at both ends: sent (by the sender's hook, or by
//! yo when it delivers one) and received (by the receiver's hook). A
//! received message's sender is only what its text claims, since anyone
//! can type the envelope it arrives in. So it's **confirmed** only when the
//! log also has the matching send ([`pair`]): from the session it names,
//! to this one, with the same text, close in time. Then the two are one
//! message. Otherwise it's **claimed**. A send with nothing received to
//! match is **sent**, or **not sent** when it didn't go.

use std::collections::HashMap;

use serde::Serialize;

use crate::Ctx;
use crate::events::{Dir, Event, EventKind, EventLog, TEXT, Via, WORD, clean};

/// How far apart a send and its receipt may be logged: a peer's message
/// arrives in seconds, but yo logs a relayed one only once the relay has
/// finished, which can take up to its deadline.
const CLOSE_MS: i64 = 90_000;

/// One message, as `yo messages` shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    /// Unix milliseconds: when it was sent, else when it was received.
    pub ts: i64,
    /// Its sender's name: for a claimed message, the name its text claims.
    /// `None`: sent by yo from a shell, not from a session.
    pub from: Option<String>,
    /// The harness's id of the session that sent it, where yo knows it.
    pub from_session: Option<String>,
    pub to: String,
    /// The harness's id of the session that received it, where yo knows it.
    pub to_session: Option<String>,
    pub via: Via,
    pub state: State,
    /// Empty when event text is off.
    pub text: String,
}

/// What yo knows of a message's sender and delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Logged at both ends: the sender is who it says.
    Confirmed,
    /// Logged only as received: the sender is only what its text claims.
    Claimed,
    /// Logged only as sent, and it went.
    Sent,
    /// Logged only as sent, and it didn't go.
    NotSent,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Confirmed => "confirmed",
            State::Claimed => "claimed",
            State::Sent => "sent",
            State::NotSent => "not sent",
        }
    }
}

/// One end's event, its names filled in.
struct End {
    ts: i64,
    harness: Option<String>,
    session: Option<String>,
    /// Every name its own session goes by, its id last.
    aka: Vec<String>,
    dir: Dir,
    from: String,
    to: String,
    text: String,
    via: Via,
    ok: bool,
}

/// Every message in the log, oldest first.
pub fn timeline(ctx: &Ctx) -> Vec<Message> {
    let log = EventLog::new(&*ctx.sys, &ctx.paths);
    log.prune();
    let mut events = Vec::new();
    log.each(|ev| {
        if matches!(ev.kind, EventKind::Message { .. }) {
            events.push(ev);
        }
    });
    let relays: HashMap<String, String> = ctx
        .harnesses
        .iter()
        .filter_map(|h| Some((h.name().to_string(), h.relay()?.sender().to_string())))
        .collect();
    build(&names(ctx, &events), &relays, events)
}

/// Which messages `yo messages` shows.
#[derive(Clone, Debug, Default)]
pub struct Select {
    /// Only those to or from this session (by any name it goes by).
    pub session: Option<String>,
    /// Only those to or from this session or one it started (`--from`).
    pub from: Option<String>,
}

/// The messages `sel` picks, oldest first.
pub fn list(ctx: &Ctx, sel: &Select) -> Vec<Message> {
    let mut who: Vec<String> = Vec::new();
    if let Some(s) = &sel.session {
        who.extend(names_of(ctx, s));
    }
    if let Some(f) = &sel.from {
        who.extend(names_of(ctx, f));
        for e in crate::session::started_from(ctx, f) {
            who.extend(e.record.name.clone());
            who.extend(e.record.id().map(str::to_string));
        }
    }
    let all = timeline(ctx);
    if sel.session.is_none() && sel.from.is_none() {
        return all;
    }
    involving(all, &who)
}

/// The messages with `who` at either end: by name or by session id.
pub fn involving(messages: Vec<Message>, who: &[String]) -> Vec<Message> {
    let has = |s: Option<&str>| s.is_some_and(|s| who.iter().any(|w| w == s));
    messages
        .into_iter()
        .filter(|m| {
            has(m.from.as_deref())
                || has(Some(&m.to))
                || has(m.from_session.as_deref())
                || has(m.to_session.as_deref())
        })
        .collect()
}

/// The names `session` goes by, and its ids: those `yo messages NAME`
/// shows the messages of.
pub fn names_of(ctx: &Ctx, session: &str) -> Vec<String> {
    let mut who = vec![session.to_string()];
    for e in ctx.ledger().all() {
        let r = &e.record;
        if r.name.as_deref() == Some(session) || r.id() == Some(session) {
            who.extend(r.name.clone());
            who.extend(r.id().map(str::to_string));
        }
    }
    who.sort();
    who.dedup();
    who
}

/// The names each session goes by, by its id: its yo name in the ledger
/// first, then what its own messages called it (Claude's name for it, which
/// a rename can make another).
fn names(ctx: &Ctx, events: &[Event]) -> HashMap<String, Vec<String>> {
    let mut names: HashMap<String, Vec<String>> = HashMap::new();
    for e in ctx.ledger().all() {
        if let (Some(id), Some(name)) = (e.record.id(), &e.record.name) {
            names
                .entry(id.to_string())
                .or_default()
                .push(clean(name, WORD));
        }
    }
    for ev in events {
        let (Some(session), EventKind::Message { dir, from, to, .. }) = (&ev.session, &ev.kind)
        else {
            continue;
        };
        let own = clean(if *dir == Dir::Sent { from } else { to }, WORD);
        let known = names.entry(session.clone()).or_default();
        if !own.is_empty() && !known.contains(&own) {
            known.push(own);
        }
    }
    names
}

/// The timeline from the log's message events: each received one paired
/// with its send where there is one. `relays`: each harness's relay's
/// sender name.
fn build(
    names: &HashMap<String, Vec<String>>,
    relays: &HashMap<String, String>,
    events: Vec<Event>,
) -> Vec<Message> {
    let mut ends: Vec<End> = events
        .into_iter()
        .filter_map(|ev| {
            let EventKind::Message {
                dir,
                from,
                to,
                text,
                via,
                ok,
            } = ev.kind
            else {
                return None;
            };
            // The log is a file anyone could edit: clean again for printing.
            let mut from = clean(&from, WORD);
            let mut to = clean(&to, WORD);
            let own = if dir == Dir::Sent { &mut from } else { &mut to };
            let mut aka = Vec::new();
            if !own.is_empty() {
                aka.push(own.clone());
            }
            if let Some(session) = &ev.session {
                aka.extend(names.get(session).into_iter().flatten().cloned());
                aka.push(session.clone());
            }
            if own.is_empty()
                && let Some(n) = aka.first()
            {
                own.clone_from(n);
            }
            Some(End {
                ts: ev.ts,
                harness: ev.harness,
                session: ev.session,
                aka,
                dir,
                from,
                to,
                text: clean(&text, TEXT),
                via,
                ok,
            })
        })
        .collect();
    ends.sort_by_key(|e| e.ts);
    let mut paired = vec![false; ends.len()];
    let mut out = Vec::new();
    for i in 0..ends.len() {
        let r = &ends[i];
        if r.dir != Dir::Received {
            continue;
        }
        let relay = r.harness.as_ref().and_then(|h| relays.get(h));
        let send = (0..ends.len())
            .filter(|&j| !paired[j] && pair(&ends[j], r, relay.map(String::as_str)))
            .min_by_key(|&j| (ends[j].ts - r.ts).abs());
        match send {
            Some(j) => {
                paired[i] = true;
                paired[j] = true;
                let s = &ends[j];
                out.push(Message {
                    ts: s.ts,
                    from: sender(s),
                    from_session: s.session.clone(),
                    to: r.to.clone(),
                    to_session: r.session.clone(),
                    via: s.via,
                    state: State::Confirmed,
                    text: r.text.clone(),
                });
            }
            None => {
                paired[i] = true;
                out.push(Message {
                    ts: r.ts,
                    from: Some(r.from.clone()),
                    from_session: None,
                    to: r.to.clone(),
                    to_session: r.session.clone(),
                    via: r.via,
                    state: State::Claimed,
                    text: r.text.clone(),
                });
            }
        }
    }
    for (e, _) in ends.iter().zip(paired).filter(|(_, p)| !p) {
        out.push(Message {
            ts: e.ts,
            from: sender(e),
            from_session: e.session.clone(),
            to: e.to.clone(),
            to_session: None,
            via: e.via,
            state: if e.ok { State::Sent } else { State::NotSent },
            text: e.text.clone(),
        });
    }
    out.sort_by_key(|m| m.ts);
    out
}

/// A send's sender: its name, else its session's id, else nobody's
/// session (yo, from a shell).
fn sender(s: &End) -> Option<String> {
    Some(s.from.clone())
        .filter(|f| !f.is_empty())
        .or_else(|| s.session.clone())
}

/// Whether `s` is the send that received message `r` is the other end of:
/// a send that went, from the sender `r` claims (by any name it goes by,
/// or the relay's, for yo's relayed send), to `r`'s session (by any name it
/// goes by), with the same text, close in time. With no text kept there's
/// nothing to compare, so nothing is confirmed.
fn pair(s: &End, r: &End, relay: Option<&str>) -> bool {
    let from = match s.via {
        Via::Relay => relay.is_some_and(|name| r.from == name),
        Via::Peer => s.aka.contains(&r.from),
        Via::Typed | Via::Background => false,
    };
    s.dir == Dir::Sent
        && s.ok
        && from
        && r.aka.contains(&s.to)
        && !r.text.is_empty()
        && s.text == r.text
        && (s.ts - r.ts).abs() <= CLOSE_MS
        && s.session
            .as_deref()
            .is_none_or(|ss| r.session.as_deref() != Some(ss))
}

#[cfg(test)]
mod tests;
