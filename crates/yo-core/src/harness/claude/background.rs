//! Claude's background mode ([`crate::harness::Background`]): `claude
//! --bg` starts a session under Claude's own supervisor, `claude attach`
//! takes it over in a terminal, and `claude stop` stops it (see
//! "Background sessions" in the design). Checked against Claude Code
//! 2.1.333:
//!
//! - `--bg` ignores `--session-id` (it says so), so yo learns the id after
//!   the start, from the session file with the job id it printed
//!   (`backgrounded · 8c7538c7 · NAME`).
//! - `attach` and `stop` take the job id (or the name), not the session
//!   id. `stop` of a stopped one succeeds; of an unknown one, fails.
//! - `--bg --resume <session id>` continues a stopped session under its own
//!   id with its saved options, but only with no other flag: with any (or
//!   with a job id), it starts a copy under a new id. So
//!   [`Background::wake`] passes the program and nothing else.
//! - The session runs in the environment the supervisor was started with,
//!   not the one `claude --bg` ran in. So yo starts it without the
//!   variables of the session or tab yo runs in, in case that start starts
//!   the supervisor.

use super::Claude;
use crate::harness::{Argv, Background, Harness, SessionSpec, valid_background_id};

/// Variables that tie a process to the session or tab yo runs in. A
/// supervisor started with them would hand them to every background
/// session.
pub const UNSET: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_JOB_DIR",
    "YO_SESSION_KEY",
    "ITERM_SESSION_ID",
    "TMUX",
    "TMUX_PANE",
];

/// Claude's [`Background`].
pub struct ClaudeBackground;

/// The configured command's program, with any variables it sets before it
/// (`CLAUDE_CONFIG_DIR=... claude`), and none of its flags: `attach`,
/// `stop` and a resume that keeps its id take no others. Run without
/// [`UNSET`].
fn program(command: &str) -> String {
    let mut words: Vec<&str> = Vec::new();
    for w in command.split_whitespace() {
        let assigns = w.split_once('=').is_some_and(|(k, _)| {
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        words.push(w);
        if !assigns {
            break;
        }
    }
    clean(&words.join(" "))
}

/// `command`, run without [`UNSET`].
fn clean(command: &str) -> String {
    let mut line = String::from("env");
    for k in UNSET {
        line.push_str(" -u ");
        line.push_str(k);
    }
    line.push(' ');
    line.push_str(command);
    line
}

impl Background for ClaudeBackground {
    /// The TUI's command with `--bg` first, and no `--session-id`, which
    /// `--bg` ignores.
    fn start(&self, s: &SessionSpec) -> Argv {
        let mut s = s.clone();
        s.id = None;
        let mut argv = Claude.tui_command(&s);
        argv.command = clean(&argv.command);
        argv.args.insert(0, "--bg".into());
        argv
    }

    fn started(&self, out: &str) -> Option<String> {
        out.lines().find_map(|l| {
            let rest = l.trim().strip_prefix("backgrounded")?;
            let job = rest.split('·').nth(1)?.split_whitespace().next()?;
            valid_background_id(job).then(|| job.to_string())
        })
    }

    fn wake(&self, command: &str, id: &str) -> Argv {
        Argv {
            env: Vec::new(),
            command: program(command),
            args: vec!["--bg".into(), "--resume".into(), id.into()],
        }
    }

    fn take_over(&self, command: &str, bg: &str) -> Argv {
        Argv {
            env: Vec::new(),
            command: program(command),
            args: vec!["attach".into(), bg.into()],
        }
    }

    fn stop(&self, command: &str, bg: &str) -> Argv {
        Argv {
            env: Vec::new(),
            command: program(command),
            args: vec!["stop".into(), bg.into()],
        }
    }

    fn taking_over(&self, line: &str, bg: &str) -> bool {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.windows(2).any(|w| w == ["attach", bg])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ENV: &str = "env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT -u CLAUDE_CODE_SESSION_ID -u CLAUDE_CODE_MESSAGING_SOCKET -u CLAUDE_JOB_DIR -u YO_SESSION_KEY -u ITERM_SESSION_ID -u TMUX -u TMUX_PANE";

    #[test]
    fn started_reads_the_job_id() {
        let b = ClaudeBackground;
        // As 2.1.333 prints it.
        let out = "Starting background service…\nbackgrounded · 8c7538c7 · feat\n  claude agents             list sessions\n";
        assert_eq!(b.started(out).as_deref(), Some("8c7538c7"));
        assert_eq!(
            b.started("backgrounded · 3f4c43a3 (idle — send a prompt to start)")
                .as_deref(),
            Some("3f4c43a3")
        );
        for bad in [
            "",
            "backgrounded",
            "backgrounded · ",
            "backgrounded · a;b · x",
        ] {
            assert_eq!(b.started(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn commands() {
        let b = ClaudeBackground;
        let spec = SessionSpec {
            command: "claude --permission-mode auto".into(),
            dir: PathBuf::from("/w"),
            name: "feat".into(),
            id: Some("11111111-2222-4333-8444-555555555555".into()),
            model: None,
            persona: None,
            codename: "Plucky Gary".into(),
            first_message: Some("do it".into()),
            settings: Some(PathBuf::from("/s.json")),
            remote_control: None,
            args: Vec::new(),
        };
        assert_eq!(
            b.start(&spec).line(),
            format!(
                "{ENV} claude --permission-mode auto --bg --settings /s.json --name feat 'do it (FYI, your codename for this session is \"Plucky Gary\" — introduce yourself with it and use it whenever you identify this session, e.g. in notes, PR comments you'\\''re asked to post, or messages.)'"
            )
        );
        // Only the program, and what it sets: a flag would make a resume
        // start a copy.
        let cmd = "CLAUDE_CONFIG_DIR=/c claude --permission-mode auto";
        assert_eq!(
            b.wake(cmd, "s-1").line(),
            format!("{ENV} CLAUDE_CONFIG_DIR=/c claude --bg --resume s-1")
        );
        assert_eq!(
            b.take_over(cmd, "8c7538c7").line(),
            format!("{ENV} CLAUDE_CONFIG_DIR=/c claude attach 8c7538c7")
        );
        assert_eq!(
            b.stop("claude", "8c7538c7").line(),
            format!("{ENV} claude stop 8c7538c7")
        );
    }

    #[test]
    fn taking_over() {
        let b = ClaudeBackground;
        assert!(b.taking_over("/Users/x/.local/bin/claude attach 8c7538c7", "8c7538c7"));
        assert!(!b.taking_over("claude attach 8c7538c70", "8c7538c7"));
        assert!(!b.taking_over("claude stop 8c7538c7", "8c7538c7"));
        assert!(!b.taking_over("-zsh", "8c7538c7"));
    }
}
