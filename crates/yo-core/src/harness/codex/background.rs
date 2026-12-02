//! Codex's background mode ([`crate::harness::Background`]): a thread on
//! yo's own app-server ([`super::server`]), which the TUI takes over with
//! `codex --remote unix://PATH resume ID` (see "Background sessions" in
//! the design). Checked against Codex 0.172.0:
//!
//! - **Ids:** the thread's id is the session's id, and its background id,
//!   known as soon as `thread/start` answers.
//! - **Its first turn** is what makes it a session: before it there's no
//!   rollout, and nothing (the TUI included) can resume the thread. So a
//!   background Codex session always starts with its brief.
//! - **Trust and sandbox:** a thread started this way asks nothing. It
//!   gets what the TUI would in its directory: `workspace-write` in a
//!   trusted project, `read-only` in any other, and approvals asked for.
//!   The person answers them by taking it over: the TUI joins with the
//!   approval showing. Its `PermissionRequest` hook runs there, so "needs
//!   you" works as in a tab.
//! - **Messages:** `yo NAME 'text'` sends in the person's voice, with no
//!   tab: `turn/steer` into the running turn, or `turn/start` when there's
//!   none. A TUI taking it over shows it as the person's prompt.
//! - **Stopping:** `turn/interrupt` ends its turn. An idle thread with no
//!   client unloads about 60s later; nothing more is needed, and a stopped
//!   one starts again when it's taken over or sent a message, so there's
//!   nothing to wake.

use serde_json::{Value, json};

use super::server::{self, Files};
use super::{NAME, instructions};
use crate::harness::{Argv, Background, BgCall, ServerCall, SessionSpec, program_words};
use crate::sys::Sys;
use crate::{Ctx, Error, Result};

/// Codex's [`Background`].
pub struct CodexBackground;

/// Its last turn, if it's still running.
fn running_turn(thread: &Value) -> Option<String> {
    thread["turns"]
        .as_array()?
        .last()
        .filter(|t| t["status"] == "inProgress")
        .and_then(|t| t["id"].as_str())
        .map(str::to_string)
}

fn text(t: &str) -> Value {
    json!([{"type": "text", "text": t}])
}

impl Background for CodexBackground {
    fn start(&self, s: &SessionSpec) -> BgCall {
        BgCall::Server(ServerCall::Start {
            program: program_words(&s.command),
            dir: s.dir.clone(),
            instructions: instructions(&s.codename),
            model: s.model.clone(),
            brief: s.first_message.clone().unwrap_or_default(),
        })
    }

    fn wake(&self, _command: &str, _id: &str) -> Option<BgCall> {
        None
    }

    fn take_over(&self, sys: &dyn Sys, command: &str, bg: &str) -> Argv {
        Argv {
            env: Vec::new(),
            command: program_words(command),
            args: vec![
                "--remote".into(),
                Files::new(sys).address(),
                "resume".into(),
                bg.into(),
            ],
        }
    }

    fn stop(&self, command: &str, bg: &str) -> BgCall {
        BgCall::Server(ServerCall::Stop {
            program: program_words(command),
            id: bg.to_string(),
            ending: false,
        })
    }

    fn taking_over(&self, line: &str, bg: &str) -> bool {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.contains(&"--remote") && words.windows(2).any(|w| w == ["resume", bg])
    }

    fn call(
        &self,
        ctx: &Ctx,
        call: &ServerCall,
        notes: &mut Vec<String>,
    ) -> Result<Option<String>> {
        match call {
            ServerCall::Start {
                program,
                dir,
                instructions,
                model,
                brief,
            } => {
                if brief.trim().is_empty() {
                    return Err(Error::Refused(
                        "a background Codex session needs a brief: it's a session only once it has had a first turn".to_string(),
                    ));
                }
                let mut c = server::connect(&*ctx.sys, program, notes)?;
                let t = c.call(
                    "thread/start",
                    json!({
                        "cwd": dir,
                        "developerInstructions": instructions,
                        "model": model,
                    }),
                )?;
                let id = t["thread"]["id"]
                    .as_str()
                    .filter(|id| crate::harness::valid_session_id(id))
                    .ok_or_else(|| {
                        Error::Failed(format!("yo's {NAME} server didn't say the new thread's id"))
                    })?
                    .to_string();
                c.call("turn/start", json!({"threadId": id, "input": text(brief)}))?;
                Ok(Some(id))
            }
            ServerCall::Stop { ending: true, .. } => Ok(None),
            ServerCall::Stop { id, .. } => {
                // The server as it is: one started with another command
                // still runs the turn, and refusing it would leave the turn
                // running. Not running, there's no turn to stop.
                let Some(mut c) = server::attach(&*ctx.sys)? else {
                    return Ok(None);
                };
                if !c.loaded()?.contains(id) {
                    return Ok(None);
                }
                let r = c.call("thread/read", json!({"threadId": id, "includeTurns": true}))?;
                if let Some(turn) = running_turn(&r["thread"]) {
                    c.call("turn/interrupt", json!({"threadId": id, "turnId": turn}))?;
                }
                Ok(None)
            }
        }
    }

    fn ready(&self, ctx: &Ctx, program: &str, notes: &mut Vec<String>) -> Result<()> {
        server::connect(&*ctx.sys, program, notes).map(drop)
    }

    /// An idle thread no client holds unloads about 60s later, and its
    /// `SessionEnd` hook fires as for `/quit`.
    fn unloads_idle(&self) -> bool {
        true
    }

    fn sends(&self) -> bool {
        true
    }

    fn send(
        &self,
        ctx: &Ctx,
        command: &str,
        bg: &str,
        message: &str,
        notes: &mut Vec<String>,
    ) -> Result<String> {
        let mut c = server::connect(&*ctx.sys, &program_words(command), notes)?;
        // Loads it if it had unloaded, and gives its turns.
        let r = c.call("thread/resume", json!({"threadId": bg}))?;
        let running = running_turn(&r["thread"]);
        if let Some(turn) = &running {
            let steered = c.call(
                "turn/steer",
                json!({"threadId": bg, "expectedTurnId": turn, "input": text(message)}),
            );
            if steered.is_ok() {
                return Ok("into its running turn".to_string());
            }
        }
        // Idle, or steering was refused (the turn ended meanwhile, say). On
        // a thread mid-turn, Codex 0.172.0 adds a start to that turn, and
        // says so by answering with its id.
        let t = c.call(
            "turn/start",
            json!({"threadId": bg, "input": text(message)}),
        )?;
        let joined = t["turn"]["id"]
            .as_str()
            .is_some_and(|id| running.as_deref() == Some(id));
        Ok(if joined {
            "into its running turn".to_string()
        } else {
            "as a new turn".to_string()
        })
    }
}

#[cfg(test)]
mod tests;
