//! A session's history, as the app shows it under Send: what it was told
//! (its brief, then each prompt, typed in its tab or sent to it) and the
//! messages to and from it, oldest first. Prompts only where its harness's
//! hook logs them (Claude's; for Codex, its brief from its record, and its
//! messages). What it said back isn't here: yo doesn't log a session's
//! replies.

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

/// A session's history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// What was said, oldest first.
    pub said: Vec<Said>,
    /// Whether its prompts are listed: its harness's hook logs them
    /// ([`Capabilities::logs_prompts`]). Without, only its brief (from its
    /// record) and its messages are.
    ///
    /// [`Capabilities::logs_prompts`]: crate::harness::Capabilities::logs_prompts
    pub prompts: bool,
}

/// Session `e`'s history. Its prompts are the events of its harness id
/// once it has one (a session started inside it inherits its key, not its
/// id), else of its key. A prompt that is a message yo delivered (the same
/// text, close in time) is shown once, as the message.
pub fn of(ctx: &Ctx, e: &Entry) -> History {
    let logs = ctx
        .harness_of(&e.record)
        .is_ok_and(|h| h.capabilities().logs_prompts);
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
    let brief = e.record.brief.as_deref().filter(|b| !b.trim().is_empty());
    let mut out: Vec<Said> = Vec::new();
    if logs {
        for (i, (ts, text)) in prompts.into_iter().enumerate() {
            let brief = brief.is_some() && i == 0;
            if !brief && delivered(ts, &text) {
                continue;
            }
            out.push(Said::Prompt { ts, text, brief });
        }
    } else if let Some(b) = brief {
        // When it was started: its record's.
        let ts = e.record.created_at.unwrap_or(0).saturating_mul(1000);
        out.push(Said::Prompt {
            ts,
            text: b.to_string(),
            brief: true,
        });
    }
    out.extend(msgs.into_iter().map(Said::Message));
    out.sort_by_key(Said::ts);
    History {
        said: out,
        prompts: logs,
    }
}

#[cfg(test)]
mod tests;
