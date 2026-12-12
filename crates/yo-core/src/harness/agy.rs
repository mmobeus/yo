//! Google's Antigravity CLI harness (`agy`, checked against 1.5.30): launch
//! and resume.
//!
//! What `agy` offers, and what yo uses of it:
//!
//! - **The program:** `agy` is a link to the cask's `antigravity`, which is
//!   what runs: its process is named `antigravity` ([`PROGRAM`]).
//! - **Ids:** `agy` picks a conversation's id (a UUID) and has no flag to take
//!   one, so a record is written without one and learns it later
//!   ([`Harness::reported_id`]).
//! - **Its records:** under `~/.gemini/antigravity-cli/`: `conversations/<id>.db`
//!   and `conversation_summaries.db` (SQLite, which records the workspace),
//!   and `presence/<id>.lock`, which a running TUI holds while it has the
//!   conversation open. The lock is made when a conversation starts, which
//!   is at once when there's a first prompt (`-i`), before the trust prompt;
//!   plain `agy` starts none until something is typed. Quitting leaves the
//!   file, unheld. `agy conversations list` lists every conversation,
//!   wherever it ran, without its directory, so yo doesn't use it.
//! - **Live sessions, and the id of the one yo launched:** the locks held by
//!   an `agy` process, with that process's directory. A launch's is the one
//!   held in its directory by a process whose command line (its first
//!   prompt) tells it the launch's codename ([`Harness::reported_id`]): two
//!   started at once in two worktrees are told apart by where they run, and
//!   two in one checkout (`--here`) by their codenames. yo doesn't read the
//!   SQLite stores, so where a session ran, and its id, are known only while
//!   it runs ([`Harness::session_cwd`]).
//! - **The first prompt** is `-i '<message>'`, and it can follow
//!   `--conversation <id>` to resume with one. The codename goes at the end
//!   of it, as Claude's does: `agy` has no system prompt flag. A slash
//!   command goes as it is, untold. With no brief, it's asked to introduce
//!   itself, which also starts the conversation.
//! - **Trust:** `agy` asks to trust each folder it runs in, by its exact path:
//!   a worktree doesn't inherit its repo's, nor a subfolder its parent's.
//!   The answer is kept in its `settings.json` (`trustedWorkspaces`). For a
//!   worktree of a repo yo trusts, yo passes
//!   `--settings '{"trustedWorkspaces":["<dir>"]}'`, which trusts it for that
//!   session only and saves nothing; otherwise it says `agy` will ask.
//! - **Not used yet** (follow-ups): its hooks (`Stop`, `SessionStart`), its
//!   MCP servers, a relay (`--input-format stream-json`, ACP), a settings
//!   layer and personas (`--settings`, `--agent`), and a clean quit for
//!   `down`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{
    Argv, Capabilities, Harness, IdPolicy, Launch, LiveFocus, LiveSession, PrepareAsk, Prepared,
    SessionSpec, valid_session_id,
};
use crate::plan::Note;
use crate::sys::Sys;
use crate::{Ctx, Result};

/// Its name, in config and the ledger.
pub const NAME: &str = "agy";

/// The program `agy` runs: its process's name.
pub const PROGRAM: &str = "antigravity";

#[derive(Debug, Default)]
pub struct Agy;

impl Harness for Agy {
    fn name(&self) -> &str {
        NAME
    }

    fn default_command(&self) -> &str {
        "agy"
    }

    fn program(&self) -> &str {
        PROGRAM
    }

    fn ids(&self) -> IdPolicy {
        IdPolicy::Reported
    }

    /// Every conversation lock an `agy` process holds, with that process's
    /// directory. `agy` doesn't say what a session is doing.
    fn live(&self, sys: &dyn Sys) -> Vec<LiveSession> {
        let mut out: Vec<LiveSession> = held(sys)
            .into_iter()
            .map(|h| {
                let written = modified_ms(
                    &store(sys)
                        .join("conversations")
                        .join(format!("{}.db", h.id)),
                );
                LiveSession {
                    harness: NAME.to_string(),
                    id: h.id,
                    pid: h.pid,
                    cwd: h.cwd,
                    name: None,
                    updated_at: written.unwrap_or(0),
                    status: None,
                    status_since: None,
                    shared: None,
                    background: None,
                    context_pct: None,
                    focus: LiveFocus {
                        activity: written.map(|ms| ms.div_euclid(1000)),
                        ..LiveFocus::default()
                    },
                }
            })
            .collect();
        out.sort_by_key(|s| s.pid);
        out
    }

    /// `--model`.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            models: true,
            ..Capabilities::default()
        }
    }

    /// Trust for a folder `agy` hasn't trusted: for a worktree of a repo yo
    /// trusts, `--settings` trusting it for this session; otherwise a
    /// warning that `agy` will ask in the tab. The configured command's own
    /// `--settings` would clash with a second, so then it's the warning too.
    fn prepare(&self, ctx: &Ctx, p: &PrepareAsk<'_>) -> Result<Prepared> {
        let sys = &*ctx.sys;
        let mut out = Prepared::default();
        let real = fs::canonicalize(p.dir).unwrap_or_else(|_| p.dir.to_path_buf());
        let dirs: Vec<&Path> = if real == p.dir {
            vec![p.dir]
        } else {
            vec![p.dir, &real]
        };
        let trusted = trusted_workspaces(sys);
        if dirs.iter().any(|d| trusted.iter().any(|t| t == d)) {
            return Ok(out);
        }
        let yo_trusts = p.trusted;
        let own_settings = p
            .command
            .split_whitespace()
            .any(|w| w.starts_with("--settings"));
        if yo_trusts && !own_settings {
            let list: Vec<String> = dirs
                .iter()
                .map(|d| d.to_string_lossy().into_owned())
                .collect();
            out.args = vec![
                "--settings".into(),
                serde_json::json!({ "trustedWorkspaces": list }).to_string(),
            ];
        } else {
            out.notes.push(Note::Warn(format!(
                "agy will ask to trust {} in the new tab: it asks once for each folder, worktrees included",
                p.dir.display()
            )));
        }
        Ok(out)
    }

    /// `<command> [FLAGS] -i MESSAGE`, the codename told in the message.
    fn tui_command(&self, s: &SessionSpec) -> Argv {
        let mut args = flags(s);
        args.push("-i".into());
        args.push(first_message(s.first_message.as_deref(), &s.codename));
        Argv {
            env: Vec::new(),
            command: s.command.clone(),
            args,
        }
    }

    /// `<command> --conversation ID [FLAGS] [-i MESSAGE]`: the message as
    /// it is, since the conversation has the codename already.
    fn resume_command(&self, id: &str, s: &SessionSpec) -> Argv {
        let mut args = vec!["--conversation".to_string(), id.to_string()];
        args.extend(flags(s));
        if let Some(m) = s.first_message.clone().filter(|m| !m.is_empty()) {
            args.push("-i".into());
            args.push(m);
        }
        Argv {
            env: Vec::new(),
            command: s.command.clone(),
            args,
        }
    }

    /// Where it runs, while it runs: `agy`'s own record of it is in SQLite,
    /// which yo doesn't read.
    fn session_cwd(&self, sys: &dyn Sys, id: &str) -> Option<PathBuf> {
        held(sys).into_iter().find(|h| h.id == id).map(|h| h.cwd)
    }

    /// The conversation whose lock an `agy` process in the launch's
    /// directory holds, that isn't `taken`, and that is this launch's: its
    /// command line (its `-i` message) tells it this launch's codename, or,
    /// for a launch whose message couldn't (a slash command), tells it none
    /// and its lock was made within a minute of the launch, as agy makes it
    /// at once. A session started later in the same directory (`--here`)
    /// has another codename, and one resumed there (`--conversation`) none
    /// and an older lock. Ones with the codename first, then the earliest.
    /// Found only while it runs.
    fn reported_id(&self, sys: &dyn Sys, l: &Launch<'_>, taken: &[String]) -> Option<String> {
        let mut found: Vec<(bool, i64, String)> = held(sys)
            .into_iter()
            .filter(|h| !taken.contains(&h.id) && super::same_dir(&h.cwd, l.dir))
            .filter_map(|h| {
                let at = modified_ms(&h.lock)?.div_euclid(1000);
                let line = sys.procs().command(h.pid).unwrap_or_default();
                let named = told_in(&line);
                let ours = !l.codename.is_empty() && named == Some(l.codename);
                let near = named.is_none() && (at - l.since).abs() <= 60;
                (ours && at >= l.since - 60 || near).then_some((!ours, at, h.id))
            })
            .collect();
        found.sort();
        found.into_iter().next().map(|(_, _, id)| id)
    }
}

/// What tells a session its codename, before the codename itself.
const TOLD: &str = "codename for this session is \"";

/// The codename a command line tells its session ([`first_message`]), if any.
fn told_in(line: &str) -> Option<&str> {
    let rest = &line[line.find(TOLD)? + TOLD.len()..];
    rest.find('"').map(|end| &rest[..end])
}

/// The flags new and resumed sessions share: [`super::Harness::prepare`]'s,
/// then the model.
fn flags(s: &SessionSpec) -> Vec<String> {
    let mut args: Vec<String> = s.args.clone();
    if let Some(m) = &s.model {
        args.push("--model".into());
        args.push(m.clone());
    }
    args
}

/// The first message, telling the session its codename: at its end, or, with
/// no brief, as all of it. A slash command goes as it is, since words after
/// it would be its arguments.
fn first_message(brief: Option<&str>, codename: &str) -> String {
    let use_it = "use it whenever you identify this session, e.g. in notes, PR comments you're asked to post, or messages.";
    match brief.filter(|b| !b.is_empty()) {
        Some(b) if b.starts_with('/') || codename.is_empty() => b.to_string(),
        Some(b) => {
            format!("{b} (FYI, your {TOLD}{codename}\" — introduce yourself with it and {use_it})")
        }
        None if codename.is_empty() => {
            "Briefly introduce yourself, then wait for instructions.".into()
        }
        None => format!(
            "Your {TOLD}{codename}\". Briefly introduce yourself by codename, then wait for instructions."
        ),
    }
}

/// `~/.gemini/antigravity-cli`, where `agy` keeps its conversations.
fn store(sys: &dyn Sys) -> PathBuf {
    sys.home().join(".gemini").join("antigravity-cli")
}

/// The folders `agy` has been told to trust (`settings.json`'s
/// `trustedWorkspaces`). None when it can't be read.
fn trusted_workspaces(sys: &dyn Sys) -> Vec<PathBuf> {
    let text = fs::read_to_string(store(sys).join("settings.json")).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    v["trustedWorkspaces"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| d.as_str())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

/// A conversation lock an `agy` process holds.
struct Held {
    id: String,
    pid: u32,
    cwd: PathBuf,
    lock: PathBuf,
}

/// Every conversation lock held by an `agy` process (by its program's name,
/// or the link's, as Linux names a process run through it) whose
/// directory can be read.
fn held(sys: &dyn Sys) -> Vec<Held> {
    let Ok(rd) = fs::read_dir(store(sys).join("presence")) else {
        return Vec::new();
    };
    let mut locks: Vec<(String, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let id = p.file_name()?.to_str()?.strip_suffix(".lock")?.to_string();
            valid_session_id(&id).then_some((id, p))
        })
        .collect();
    if locks.is_empty() {
        return Vec::new();
    }
    locks.sort();
    let paths: Vec<PathBuf> = locks.iter().map(|(_, p)| p.clone()).collect();
    let holders = sys.procs().holders(&paths);
    locks
        .into_iter()
        .filter_map(|(id, lock)| {
            let (pid, _) = holders.iter().find(|(_, n)| *n == lock)?;
            if !(super::runs(sys, *pid, PROGRAM) || super::runs(sys, *pid, NAME)) {
                return None;
            }
            let cwd = sys.procs().cwd(*pid)?;
            Some(Held {
                id,
                pid: *pid,
                cwd,
                lock,
            })
        })
        .collect()
}

/// When `path` was last written, in unix milliseconds.
fn modified_ms(path: &Path) -> Option<i64> {
    let t = fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(t.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

#[cfg(test)]
mod tests;
