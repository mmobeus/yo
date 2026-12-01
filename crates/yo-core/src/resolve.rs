//! `yo NAME`: what NAME means, in one ordered lookup. Pure over the
//! registry, the ledger and the live sessions; the caller acts on it. In
//! bash this order was spread over `main`, `cmd_reach` and
//! `cmd_home_reach`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::harness::LiveSession;
use crate::ledger::{Entry, State, state_of};
use crate::registry::Registry;

#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    /// Create a session: NAME is a repo or profile (positionally), a flag
    /// was given, or nothing else matched.
    New,
    /// A registered agent: its home (`yo agent NAME`).
    Agent(String),
    /// A live session, by the harness's own name for it.
    Live(Box<LiveSession>),
    /// A ledger session, by yo name, id or 8+ character id prefix, that's
    /// running or can be resumed.
    Ledger(Box<Entry>, State),
    /// NAME's home: a repo keyed `NAME-home`, or whose clone is named that.
    Home { repo: String, target: HomeTarget },
    /// Nothing matched and there's no flag, but NAME looks like a mistyping
    /// of `command` (see [`near_command`]): refuse rather than start a
    /// session named that. `yo -- NAME` counts as a flag.
    NearCommand { name: String, command: String },
}

impl Resolved {
    /// `yo NAME --no-focus`: a background message is for a session that's
    /// there. NAME naming none, or a `NAME-home` repo with none, would start
    /// one, its tab in front, so it's refused with how to start it. An
    /// agent's home is `agent::plan_home`'s to refuse, as it knows whether
    /// one is recorded.
    pub fn check_background(&self, name: &str) -> Result<()> {
        match self {
            Resolved::New => Err(Error::Refused(format!(
                "--no-focus is for messaging a session; no session is named '{name}'"
            ))),
            Resolved::Home {
                target: HomeTarget::New,
                ..
            } => Err(Error::Refused(format!(
                "--no-focus is for messaging a session; {name}'s home has none. Start one with `yo {name} 'message'`"
            ))),
            _ => Ok(()),
        }
    }

    /// `yo NAME --via=tab`: a message for a session that's there, as for
    /// `--no-focus`, never one started. (`--via=relay` is
    /// [`crate::reach::plan_relay_to`]'s.)
    pub fn check_via(&self, name: &str) -> Result<()> {
        match self {
            Resolved::New | Resolved::NearCommand { .. } => Err(Error::Refused(format!(
                "--via is for messaging a running session; no session is named '{name}'"
            ))),
            Resolved::Home {
                target: HomeTarget::New,
                ..
            } => Err(Error::Refused(format!(
                "--via is for messaging a running session; {name}'s home has none. Start one with `yo {name} 'message'`"
            ))),
            _ => Ok(()),
        }
    }
}

/// The session `yo NAME` reaches in a home repo's clone.
#[derive(Clone, Debug, PartialEq)]
pub enum HomeTarget {
    /// A ledger session running there, or the latest ready one.
    Ledger(Box<Entry>, State),
    /// A live session there the ledger doesn't know.
    Live(Box<LiveSession>),
    /// None: start one in place.
    New,
}

/// More than one session matches.
#[derive(Clone, Debug, PartialEq)]
pub struct Ambiguous {
    pub query: String,
    /// The ledger's matches; empty when it's live sessions that share a name.
    pub entries: Vec<Entry>,
    pub live: usize,
}

/// `args` are the positional arguments; `has_flags` whether any flag was
/// given (which always means create); `commands` the CLI's command names
/// and aliases, for [`Resolved::NearCommand`].
pub fn resolve(
    reg: &Registry,
    entries: &[Entry],
    live: &[LiveSession],
    args: &[String],
    has_flags: bool,
    commands: &[&str],
) -> Result<Resolved, Ambiguous> {
    let (Some(name), 1..=2) = (args.first(), args.len()) else {
        return Ok(Resolved::New);
    };
    if has_flags || reg.repo(name).is_some() || reg.profile(name).is_some() {
        return Ok(Resolved::New);
    }
    if reg.agent(name).is_some() {
        return Ok(Resolved::Agent(name.clone()));
    }

    // A live session by its own name.
    let named: Vec<&LiveSession> = live
        .iter()
        .filter(|l| l.name.as_deref() == Some(name))
        .collect();
    match named.as_slice() {
        [one] => return Ok(Resolved::Live(Box::new((*one).clone()))),
        [] => {}
        many => {
            return Err(Ambiguous {
                query: name.clone(),
                entries: Vec::new(),
                live: many.len(),
            });
        }
    }

    // A ledger session by yo name or id, else by id prefix.
    let mut hits: Vec<&Entry> = entries
        .iter()
        .filter(|e| {
            e.record.session_id.as_deref() == Some(name) || e.record.name.as_deref() == Some(name)
        })
        .collect();
    if hits.is_empty() && name.len() >= 8 {
        hits = entries
            .iter()
            .filter(|e| {
                e.record
                    .session_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with(name.as_str()))
            })
            .collect();
    }
    match hits.as_slice() {
        [] => {}
        [one] => {
            let st = state_of(&one.record, live);
            // Gone, or no id: nothing to reach, so NAME falls through.
            if matches!(st, State::Running { .. } | State::Ready | State::Ended) {
                return Ok(Resolved::Ledger(Box::new((*one).clone()), st));
            }
        }
        many => {
            return Err(Ambiguous {
                query: name.clone(),
                entries: many.iter().map(|e| (*e).clone()).collect(),
                live: 0,
            });
        }
    }

    if let Some(repo) = home_repo(reg, name) {
        let dir = reg.repo(&repo).map(|r| r.path.clone()).unwrap_or_default();
        return Ok(Resolved::Home {
            target: home_target(&dir, entries, live),
            repo,
        });
    }
    if let Some(command) = near_command(name, commands.iter().copied()) {
        return Ok(Resolved::NearCommand {
            name: name.clone(),
            command: command.to_string(),
        });
    }
    Ok(Resolved::New)
}

/// The repo that's NAME's home: keyed `NAME-home`, else the first whose
/// clone's directory is named that.
fn home_repo(reg: &Registry, name: &str) -> Option<String> {
    let want = format!("{name}-home");
    if reg.repo(&want).is_some() {
        return Some(want);
    }
    reg.repos()
        .iter()
        .find(|r| r.path.file_name().is_some_and(|f| *f == *want))
        .map(|r| r.key.clone())
}

fn real(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// In a home's clone: a ledger session running there, else a live one the
/// ledger doesn't know, else the most recently used ready one. One quit
/// with `/exit` is left alone, so the next `yo NAME` starts fresh.
fn home_target(dir: &Path, entries: &[Entry], live: &[LiveSession]) -> HomeTarget {
    let d = real(dir);
    let mut here: Vec<(&Entry, State)> = entries
        .iter()
        .filter(|e| real(&e.record.worktree) == d)
        .map(|e| (e, state_of(&e.record, live)))
        .collect();
    here.sort_by_key(|(e, _)| {
        std::cmp::Reverse(e.record.updated_at.or(e.record.created_at).unwrap_or(0))
    });
    if let Some((e, st)) = here
        .iter()
        .find(|(_, s)| matches!(s, State::Running { .. }))
    {
        return HomeTarget::Ledger(Box::new((*e).clone()), *st);
    }
    if let Some(l) = live
        .iter()
        .filter(|l| real(&l.cwd) == d)
        .max_by_key(|l| l.updated_at)
    {
        return HomeTarget::Live(Box::new(l.clone()));
    }
    if let Some((e, st)) = here.iter().find(|(_, s)| *s == State::Ready) {
        return HomeTarget::Ledger(Box::new((*e).clone()), *st);
    }
    HomeTarget::New
}

/// The command in `commands` that `word` looks like a mistyping of, if any:
/// within a Damerau-Levenshtein distance of 1 of a command of up to 4
/// letters, or 2 of a longer one; the closest wins, the first on a tie.
/// Only words of lowercase letters and `-` are compared, so URLs,
/// `issue_91`, `sesh_...` and the like never match.
pub fn near_command<'a>(
    word: &str,
    commands: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
        return None;
    }
    let mut best: Option<(usize, &str)> = None;
    for c in commands {
        let d = osa_distance(word, c);
        let max = if c.chars().count() <= 4 { 1 } else { 2 };
        if d <= max && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

/// Edits (insert, delete, substitute, swap two neighbours) from `a` to `b`:
/// optimal string alignment, the restricted Damerau-Levenshtein distance.
fn osa_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, v) in d[0].iter_mut().enumerate() {
        *v = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests;
