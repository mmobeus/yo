//! A session's history, as the app shows it under Send: what it was told
//! (its brief, then each prompt, typed in its tab or sent to it) and the
//! messages to and from it, oldest first. What it said back isn't here: yo
//! doesn't log a session's replies.

use crate::Ctx;
use crate::events::{EventKind, EventLog};
use crate::ledger::Entry;
use crate::messages::{self, CLOSE_MS, Message, Select};

/// One thing said in a session's history.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// A prompt it was given: its brief (the first prompt of a session
    /// started with one), or one typed or sent since. Empty when event text
    /// is off.
    Prompt { ts: i64, text: String, brief: bool },
    /// A message to or from it, as `yo messages` lists it.
    Message(Message),
}

impl Said {
    pub fn ts(&self) -> i64 {
        match self {
            Said::Prompt { ts, .. } => *ts,
            Said::Message(m) => m.ts,
        }
    }
}

/// Session `e`'s history, oldest first. Its prompts are the events of its
/// harness id once it has one (a session started inside it inherits its
/// key, not its id), else of its key. A prompt that is a message yo
/// delivered (the same text, close in time) is shown once, as the message.
pub fn of(ctx: &Ctx, e: &Entry) -> Vec<Said> {
    let id = e.record.id();
    let log = EventLog::new(&*ctx.sys, &ctx.paths);
    log.prune();
    let mut prompts: Vec<(i64, String)> = Vec::new();
    log.each(|ev| {
        let EventKind::Prompt { text } = ev.kind else {
            return;
        };
        let its = match id {
            Some(id) => ev.session.as_deref() == Some(id),
            None => ev.key.as_deref() == Some(e.key.0.as_str()),
        };
        if its {
            prompts.push((ev.ts, text));
        }
    });
    let found = e.record.name.as_deref().or(id).map(|who| {
        let sel = Select {
            session: Some(who.to_string()),
            from: None,
        };
        messages::list(ctx, &sel)
    });
    let msgs = found.unwrap_or_default();
    let delivered = |ts: i64, text: &str| {
        !text.trim().is_empty()
            && msgs
                .iter()
                .any(|m| m.text.trim() == text.trim() && (m.ts - ts).abs() <= CLOSE_MS)
    };
    let has_brief = e
        .record
        .brief
        .as_deref()
        .is_some_and(|b| !b.trim().is_empty());
    let mut out: Vec<Said> = Vec::new();
    for (i, (ts, text)) in prompts.into_iter().enumerate() {
        let brief = has_brief && i == 0;
        if !brief && delivered(ts, &text) {
            continue;
        }
        out.push(Said::Prompt { ts, text, brief });
    }
    out.extend(msgs.into_iter().map(Said::Message));
    out.sort_by_key(Said::ts);
    out
}

#[cfg(test)]
mod tests;
