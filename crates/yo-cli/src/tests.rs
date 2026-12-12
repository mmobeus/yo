//! What the read-only commands print, against the fake `Sys` under a
//! temporary `HOME`.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use yo_core::fake::{FakeSys, TempDir};
use yo_core::sys::Sys;

use crate::cli::Cli;
use crate::run::run;

struct Out {
    code: i32,
    out: String,
    err: String,
}

fn yo(sys: &Arc<FakeSys>, cwd: &Path, args: &[&str]) -> Out {
    let cli = Cli::from_args(std::iter::once("yo").chain(args.iter().copied())).unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&cli, sys.clone(), cwd, &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// A sandbox with a config at `~/.config/yo/config.json`.
fn sandbox(config: Option<&str>) -> (TempDir, Arc<FakeSys>) {
    let t = TempDir::new().unwrap();
    if let Some(c) = config {
        let p = t.path().join(".config/yo");
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("config.json"), c).unwrap();
    }
    let sys = Arc::new(FakeSys::new(t.path()));
    (t, sys)
}

/// Everything after the guide: the registry.
fn registry_part(help: &str) -> &str {
    &help[help.find("configured repos:").unwrap()..]
}

#[test]
fn help_and_config_show_list_the_registry() {
    let (t, sys) = sandbox(Some(
        r#"{"profiles": {"work": {"dir": "~/work", "owners": ["acme"],
                                  "repos": {"api": {"path": "/src/api", "base": "dev"}}},
                         "empty": {}},
            "repos": {"yo": {"path": "~/yo"}, "home": {"path": "/src/home", "mode": "here"}},
            "agents": {"cindy": {"repo": "yo"}}}"#,
    ));
    let home = t.path().display().to_string();
    sys.answer_ok(
        "git",
        &[
            "-C",
            &format!("{home}/yo"),
            "symbolic-ref",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
        "origin/main",
    );
    let help = yo(&sys, t.path(), &["help"]);
    assert_eq!(help.code, 0);
    assert!(
        help.out
            .starts_with("yo — spin up / tear down an iTerm2 work session")
    );
    let want = format!(
        "configured repos:
  (from {home}/.config/yo/config.json)
  * yo           {home}/yo (base: main)
    home         /src/home (base: main, in place)
    api          /src/api (base: dev, profile: work)
  (* = default)
profiles:
    work         {home}/work  owners: acme  repos: api
    empty        repos: (none)
agents:
    cindy        repo: yo
"
    );
    assert_eq!(registry_part(&help.out), want);

    let show = yo(&sys, t.path(), &["config"]);
    assert_eq!(
        show.out,
        format!("config: {home}/.config/yo/config.json\n{want}")
    );
    let path = yo(&sys, t.path(), &["config", "path"]);
    assert_eq!(path.out, format!("{home}/.config/yo/config.json\n"));
}

#[test]
fn single_repo_mode() {
    let (t, sys) = sandbox(None);
    let home = t.path().display().to_string();
    sys.answer_ok(
        "git",
        &["-C", "/w/proj", "rev-parse", "--show-toplevel"],
        "/w/proj",
    );
    sys.answer_ok(
        "git",
        &["-C", "/w/proj", "rev-parse", "--git-common-dir"],
        ".git",
    );
    let out = yo(&sys, Path::new("/w/proj"), &["config", "show"]);
    assert_eq!(
        out.out,
        format!(
            "config: none yet ({home}/.config/yo/config.json)
configured repos:
  (no config file — single-repo mode, inferred from the current clone)
  * proj         /w/proj (base: main)
  (* = default)
"
        )
    );
}

#[test]
fn a_bad_config_is_an_error() {
    let (t, sys) = sandbox(Some(r#"{"repo": {}}"#));
    let out = yo(&sys, t.path(), &["help"]);
    assert_eq!(out.code, 1);
    assert!(out.err.starts_with(&format!(
        "yo: {}/.config/yo/config.json: unknown field `repo`",
        t.path().display()
    )));
    assert_eq!(out.out, "");
}

#[test]
fn sessions_empty() {
    let (t, sys) = sandbox(Some("{}"));
    let out = yo(&sys, t.path(), &["sessions"]);
    assert_eq!(
        out.out,
        format!(
            "no sessions in the ledger ({}/.local/state/yo/sessions)\n",
            t.path().display()
        )
    );
}

#[test]
fn sessions_lists_and_adopts() {
    let (t, sys) = sandbox(Some(r#"{"repos": {"api": {"path": "~/api"}}}"#));
    let home = t.path();
    let ledger = home.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    let wt = |n: &str| {
        let p = home.join("api-worktrees").join(n);
        fs::create_dir_all(p.join(".git")).unwrap();
        p.display().to_string()
    };
    let rec =
        |key: &str, json: String| fs::write(ledger.join(format!("{key}.json")), json).unwrap();
    let (a, b, c) = (wt("a"), wt("b"), wt("c"));
    rec(
        "api-worktrees__a",
        format!(
            r#"{{"worktree": "{a}", "sessionId": "s-a", "name": "a", "title": "Fix it", "repo": "api", "codename": "Plucky Gary"}}"#
        ),
    );
    rec(
        "api-worktrees__b",
        format!(
            r#"{{"worktree": "{b}", "sessionId": "s-b", "name": "b", "repo": "api", "agent": "cindy", "home": true, "title": "Cindy (home)", "endedAt": 5}}"#
        ),
    );
    rec("id-s-g", r#"{"worktree": "/gone", "sessionId": "s-g", "name": "g", "profile": "work", "byId": true}"#.to_string());
    rec("zz", format!(r#"{{"worktree": "{a}", "name": "n"}}"#));
    // a is running; c is running and not in the ledger yet.
    let sessions = home.join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("41.json"),
        format!(r#"{{"pid": 41, "sessionId": "s-a", "cwd": "{a}"}}"#),
    )
    .unwrap();
    fs::write(
        sessions.join("42.json"),
        format!(r#"{{"pid": 42, "sessionId": "s-c", "cwd": "{c}"}}"#),
    )
    .unwrap();
    sys.add_process(41, "claude", None);
    sys.add_process(42, "claude", None);

    sys.set_now(125);
    let out = yo(&sys, home, &["sessions"]);
    assert_eq!(out.code, 0);
    assert_eq!(out.err, "adopted c (s-c) from a live session\n");
    // Ended at 5, by a clock at 125.
    let rows: Vec<&str> = out.out.lines().collect();
    assert_eq!(
        rows[..6],
        [
            "STATE    NAME  REPO    HARNESS  SINCE  TITLE",
            "running  a     api     claude   -      Fix it",
            "running  c     api     claude   -      c",
            "ended    b     api     claude   2m     Cindy (home)",
            "gone     g     (work)  claude   -      -",
            "no-id    n     -       claude   -      -",
        ]
    );
    assert_eq!(
        rows[6..],
        [
            "",
            "ready = resumable (yo resume <name|id>, or yo resume-all); ended = quit with /exit",
            "(yo resume <name> still reopens it; resume-all skips it); gone = directory removed",
        ]
    );
}

/// Sessions of `api`: `ask` blocked on a permission prompt for two minutes,
/// `done` idle for an hour, `busy` working, and `old` not running; a clock
/// at 10000.
fn live_states() -> (TempDir, Arc<FakeSys>, std::path::PathBuf) {
    let (t, sys) = sandbox(Some(r#"{"repos": {"api": {"path": "~/src/api"}}}"#));
    let home = t.path().to_path_buf();
    let ledger = home.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    let sessions = home.join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    for (pid, name, status) in [
        (
            41,
            "busy",
            Some(r#""status": "busy", "statusUpdatedAt": 9990000"#),
        ),
        (
            42,
            "done",
            Some(r#""status": "idle", "statusUpdatedAt": 6400000"#),
        ),
        (
            43,
            "ask",
            Some(
                r#""status": "waiting", "waitingFor": "permission prompt", "statusUpdatedAt": 9880000"#,
            ),
        ),
        (0, "old", None),
    ] {
        let wt = home.join("src/api-worktrees").join(name);
        fs::create_dir_all(wt.join(".git")).unwrap();
        fs::write(
            ledger.join(format!("src__api-worktrees__{name}.json")),
            format!(
                r#"{{"worktree": "{}", "sessionId": "s-{name}", "name": "{name}", "repo": "api", "title": "T {name}", "from": "boss", "createdAt": 1000}}"#,
                wt.display()
            ),
        )
        .unwrap();
        if let Some(status) = status {
            fs::write(
                sessions.join(format!("{pid}.json")),
                format!(
                    r#"{{"pid": {pid}, "sessionId": "s-{name}", "cwd": "{}", {status}}}"#,
                    wt.display()
                ),
            )
            .unwrap();
            sys.add_process(pid, "claude", None);
        }
    }
    sys.set_now(10_000);
    (t, sys, home)
}

#[test]
fn sessions_show_what_each_is_doing_those_needing_you_first() {
    let (_t, sys, home) = live_states();
    let out = yo(&sys, &home, &["sessions"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "STATE                  NAME  REPO  HARNESS  SINCE  TITLE\n\
         needs you: permission  ask   api   claude   2m     T ask\n\
         idle                   done  api   claude   1h     T done\n\
         working                busy  api   claude   10s    T busy\n\
         ready                  old   api   claude   -      T old\n\
         \n\
         needs you = blocked until you answer it in its tab; idle = done with its turn\n\
         ready = resumable (yo resume <name|id>, or yo resume-all); ended = quit with /exit\n\
         (yo resume <name> still reopens it; resume-all skips it); gone = directory removed\n"
    );
    // The branch column is the only one that asks git.
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "--show-current"))
    );
}

#[test]
fn sessions_columns_and_filters() {
    let (_t, sys, home) = live_states();
    let ask = home.join("src/api-worktrees/ask").display().to_string();
    sys.answer_ok("git", &["-C", &ask, "branch", "--show-current"], "feat/ask");
    // ask runs in tmux.
    let rec = home.join(".local/state/yo/sessions/src__api-worktrees__ask.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"runner": "tmux", "#, 1)).unwrap();

    let out = yo(
        &sys,
        &home,
        &[
            "sessions",
            "--needs-me",
            "--columns=name,runner,pid,session-id,branch,started-by,created",
        ],
    );
    assert_eq!(
        out.out,
        "NAME  RUNNER  PID  SESSION-ID  BRANCH    STARTED-BY  CREATED\n\
         ask   tmux    43   s-ask       feat/ask  boss        2h\n"
    );
    // A record naming no runner is iTerm's.
    let out = yo(&sys, &home, &["sessions", "--columns=name,runner"]);
    assert!(out.out.contains("\ndone  iterm\n"), "{}", out.out);

    let wide = yo(&sys, &home, &["sessions", "-o", "wide", "--needs-me"]);
    assert_eq!(
        wide.out
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>(),
        [
            "STATE",
            "NAME",
            "REPO",
            "HARNESS",
            "RUNNER",
            "SINCE",
            "TITLE",
            "PID",
            "SESSION-ID",
            "CODENAME",
            "AGENT",
            "BRANCH",
            "STARTED-BY",
            "CREATED",
            "ACTIVITY",
            "COST",
            "CONTEXT",
            "TOOL",
            "PROMPT"
        ]
    );

    let none = yo(&sys, &home, &["sessions", "--repo=web"]);
    assert_eq!(none.out, "no sessions match\n");
    let none = yo(&sys, &home, &["sessions", "--harness=codex", "--needs-me"]);
    assert_eq!(none.out, "no sessions need you\n");
    let bad = yo(&sys, &home, &["sessions", "--harness=vim"]);
    assert_eq!(bad.code, 1);
    assert!(bad.err.contains("vim"), "{}", bad.err);

    for args in [
        ["sessions", "--columns=name", "-owide"],
        ["sessions", "--columns=name", "-ojson"],
        ["sessions", "--columns=nme", "--needs-me"],
    ] {
        assert!(
            Cli::from_args(std::iter::once("yo").chain(args)).is_err(),
            "{args:?}"
        );
    }
}

#[test]
fn sessions_as_json() {
    let (_t, sys, home) = live_states();
    let wt = home.join("src/api-worktrees/ask").display().to_string();
    sys.answer_ok("git", &["-C", &wt, "branch", "--show-current"], "feat/ask");
    yo_core::events::usage(
        &*sys,
        r#"{"session_id": "s-ask", "cost": {"total_cost_usd": 1.234}, "context_window": {"used_percentage": 37}}"#,
    );
    let out = yo(&sys, &home, &["sessions", "-o", "json"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let all: serde_json::Value = serde_json::from_str(&out.out).unwrap();
    let names: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ask", "done", "busy", "old"]);
    let ask = &all[0];
    assert_eq!(ask["state"], "needs-you");
    assert_eq!(ask["waitingFor"], "permission prompt");
    assert_eq!(ask["since"], 9880);
    assert_eq!(ask["pid"], 43);
    assert_eq!(ask["harness"], "claude");
    assert_eq!(ask["sessionId"], "s-ask");
    assert_eq!(ask["startedBy"], "boss");
    assert_eq!(ask["branch"], "feat/ask");
    assert_eq!(ask["mode"], "worktree");
    assert_eq!(ask["noTab"], false);
    assert_eq!(ask["costUsd"], 1.234);
    assert_eq!(ask["contextPct"], 37.0);
    // Every field is there, known or not.
    assert!(ask.as_object().unwrap().contains_key("codename"));

    // Nothing listed is still JSON.
    let none = yo(&sys, &home, &["sessions", "-ojson", "--repo=web"]);
    assert_eq!(none.out, "[]\n");
}

#[test]
fn sessions_show_the_last_prompt_and_tool_from_the_hooks() {
    let (_t, sys, home) = live_states();
    sys.set_now(9_000);
    let long = "and again ".repeat(10);
    yo_core::events::hook(
        sys.clone(),
        None,
        &format!(
            r#"{{"hook_event_name": "UserPromptSubmit", "session_id": "s-ask", "prompt": "fix the\nbuild {long}"}}"#
        ),
    );
    sys.set_now(9_940);
    yo_core::events::hook(
        sys.clone(),
        None,
        r#"{"hook_event_name": "PostToolUse", "session_id": "s-ask", "tool_name": "Bash", "tool_input": {"command": "cargo test"}}"#,
    );
    sys.set_now(10_000);
    let out = yo(
        &sys,
        &home,
        &["sessions", "--columns=name,activity,tool,prompt"],
    );
    assert_eq!(
        out.out,
        "NAME  ACTIVITY  TOOL              PROMPT\n\
         ask   1m        Bash: cargo test  fix the build and again and again and again and a…\n\
         done  -         -                 -\n\
         busy  -         -                 -\n\
         old   -         -                 -\n"
    );
    let json = yo(&sys, &home, &["sessions", "-ojson", "--needs-me"]);
    let all: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    assert_eq!(all[0]["lastTool"], "Bash");
    assert_eq!(all[0]["lastToolSummary"], "cargo test");
    assert_eq!(all[0]["lastActivity"], 9940);
    assert!(
        all[0]["lastPrompt"]
            .as_str()
            .unwrap()
            .ends_with("and again")
    );
}

#[test]
fn sessions_deletes_old_event_days_with_no_hook_running() {
    let (t, sys) = sandbox(None);
    // 2026-11-29: the oldest day kept is the 16th.
    sys.set_now(1_795_953_600);
    let events = t.path().join(".local/state/yo/events");
    fs::create_dir_all(&events).unwrap();
    for day in ["2026-11-15", "2026-11-16"] {
        fs::write(events.join(format!("{day}.jsonl")), "").unwrap();
    }
    assert_eq!(yo(&sys, t.path(), &["sessions"]).code, 0);
    assert!(!events.join("2026-11-15.jsonl").exists());
    assert!(events.join("2026-11-16.jsonl").exists());
}

/// Takes `frames` writes after the screen is cleared, then fails, which is
/// what ends `--watch`.
struct Screen {
    frames: usize,
    seen: Vec<u8>,
}

impl std::io::Write for Screen {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if b.starts_with(b"\x1b[H\x1b[?7l") {
            if self.frames == 0 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            self.frames -= 1;
        }
        self.seen.extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn watch(sys: &Arc<FakeSys>, cwd: &Path, args: &[&str], frames: usize) -> (i32, String, String) {
    let cli = Cli::from_args(std::iter::once("yo").chain(args.iter().copied())).unwrap();
    let mut out = Screen {
        frames,
        seen: Vec::new(),
    };
    let mut err = Vec::new();
    let code = run(&cli, sys.clone(), cwd, &mut out, &mut err);
    (
        code,
        String::from_utf8(out.seen).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn watch_redraws_with_focus_and_usage_until_it_cant_write() {
    let (_t, sys, home) = live_states();
    sys.set_interactive();
    yo_core::events::usage(
        &*sys,
        r#"{"session_id": "s-ask", "cost": {"total_cost_usd": 1.234}, "context_window": {"used_percentage": 37}}"#,
    );
    yo_core::events::hook(
        sys.clone(),
        None,
        r#"{"hook_event_name": "PostToolUse", "session_id": "s-ask", "tool_name": "Bash", "tool_input": {"command": "ls"}}"#,
    );
    let (code, seen, err) = watch(&sys, &home, &["sessions", "--watch", "--needs-me"], 2);
    assert_eq!(code, 0, "{err}");
    let frame = "\x1b[H\x1b[?7l\
        STATE                  NAME  REPO  HARNESS  SINCE  COST   CONTEXT  TOOL      TITLE\x1b[K\n\
        needs you: permission  ask   api   claude   2m     $1.23  37%      Bash: ls  T ask\x1b[K\n\
        \x1b[J\x1b[?7h";
    assert_eq!(seen, format!("\x1b[H\x1b[2J{frame}{frame}"));
    assert_eq!(sys.slept(), [std::time::Duration::from_secs(2); 2]);
}

#[test]
fn watch_fits_the_terminal_and_needs_one() {
    let (_t, sys, home) = live_states();
    let (code, seen, err) = watch(&sys, &home, &["sessions", "--watch"], 1);
    assert_eq!((code, seen.as_str()), (1, ""));
    assert_eq!(err, "yo: --watch needs a terminal\n");

    sys.set_interactive();
    let (code, _, err) = watch(&sys, &home, &["sessions", "--watch", "-ojson"], 1);
    assert_eq!(code, 1);
    assert!(err.contains("-o json"), "{err}");

    // Five lines (a header and four sessions) on a four-row terminal.
    sys.answer_ok("sh", &["-c", "stty size </dev/tty"], "4 80\n");
    let (_, seen, _) = watch(&sys, &home, &["sessions", "--watch", "--columns=name"], 1);
    assert_eq!(
        seen,
        "\x1b[H\x1b[2J\x1b[H\x1b[?7lNAME\x1b[K\nask\x1b[K\n… 3 more lines\x1b[K\n\x1b[J\x1b[?7h"
    );
}

#[test]
fn messages_say_what_claimed_means_and_when_none_match() {
    let (t, sys) = sandbox(None);
    let got = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": "s",
        "session_title": "rx",
        "prompt": "<cross-session-message from-name=\"tx\">\nping\n</cross-session-message>"});
    yo_core::events::hook(sys.clone(), None, &got.to_string());
    let out = yo(&sys, t.path(), &["messages"]);
    assert_eq!(
        out.out,
        "WHEN  FROM  TO  VIA   STATE    TEXT\n\
         0s    tx    rx  peer  claimed  ping\n\
         \n\
         claimed = only the message says who sent it; confirmed = its sender logged sending it too\n",
        "{}",
        out.err
    );
    let none = yo(&sys, t.path(), &["messages", "nobody"]);
    assert_eq!(none.out, "no messages match\n");
}

#[test]
fn messages_watch_shows_the_newest_that_fit() {
    let (t, sys) = sandbox(None);
    let (code, _, err) = watch(&sys, t.path(), &["messages", "--watch"], 1);
    assert_eq!((code, err.as_str()), (1, "yo: --watch needs a terminal\n"));
    sys.set_interactive();
    for (i, text) in ["one", "two", "three", "four"].iter().enumerate() {
        sys.set_now(1_795_953_600 + i as u64);
        let sent = serde_json::json!({"hook_event_name": "PostToolUse", "session_id": "s",
            "tool_name": "SendMessage", "tool_input": {"to": "rx", "message": text},
            "tool_response": {"success": false}});
        yo_core::events::hook(sys.clone(), None, &sent.to_string());
    }
    // A header and the two newest on a four-row terminal (the last row is
    // the cursor's), with no legend.
    sys.answer_ok("sh", &["-c", "stty size </dev/tty"], "4 80\n");
    let (code, seen, err) = watch(&sys, t.path(), &["messages", "--watch"], 1);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        seen,
        "\x1b[H\x1b[2J\x1b[H\x1b[?7l\
         WHEN  FROM  TO  VIA   STATE     TEXT\x1b[K\n\
         1s    s     rx  peer  not sent  three\x1b[K\n\
         0s    s     rx  peer  not sent  four\x1b[K\n\
         \x1b[J\x1b[?7h"
    );
}

#[test]
fn tui_needs_a_terminal() {
    let (t, sys) = sandbox(None);
    let got = yo(&sys, t.path(), &["tui"]);
    assert_eq!((got.code, got.out.as_str()), (1, ""));
    assert_eq!(got.err, "yo: yo tui needs a terminal\n");
}

#[test]
fn the_hook_goes_by_both_names() {
    use crate::cli::Command;
    for args in [["yo", "_hook", "codex"], ["yo", "_session-hook", "codex"]] {
        let cli = Cli::from_args(args).unwrap();
        assert!(
            matches!(&cli.command, Some(Command::Hook { harness: Some(h) }) if h == "codex"),
            "{args:?}"
        );
    }
}

#[test]
fn refusals_write_nothing() {
    let (t, sys) = sandbox(None);
    let out = yo(&sys, t.path(), &["agent", "cindy"]);
    assert_eq!(out.code, 1);
    assert!(
        out.err.starts_with("yo: unknown agent 'cindy'"),
        "{}",
        out.err
    );
    // Creating with no repo to work in refuses before anything is created.
    let out = yo(&sys, t.path(), &["some-name", "a message"]);
    assert_eq!(out.code, 1);
    assert!(out.err.starts_with("yo: no repo given"), "{}", out.err);
    // Nothing was written.
    assert!(!t.path().join(".local").exists());
}

/// A sandbox with one clone, `api`, that `detect_repo` finds from inside it.
fn with_clone() -> (TempDir, Arc<FakeSys>, std::path::PathBuf) {
    let t = TempDir::new().unwrap();
    let api = t.path().join("src/api");
    fs::create_dir_all(api.join(".git")).unwrap();
    let cfg = t.path().join(".config/yo");
    fs::create_dir_all(&cfg).unwrap();
    fs::write(
        cfg.join("config.json"),
        format!(r#"{{"repos": {{"api": {{"path": "{}"}}}}}}"#, api.display()),
    )
    .unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    let a = api.display().to_string();
    sys.answer_ok("git", &["-C", &a, "rev-parse", "--show-toplevel"], &a);
    sys.answer_ok("git", &["-C", &a, "rev-parse", "--git-common-dir"], ".git");
    sys.push_ids(["11111111-2222-4333-8444-555555555555"]);
    sys.push_picks([15, 24]);
    (t, sys, api)
}

#[test]
fn a_codex_dry_run_shows_the_trust_question_and_writes_nothing() {
    let (t, sys, api) = with_clone();
    let out = yo(&sys, &api, &["--dry-run", "--harness=codex", "feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let want = format!("  - ask: Codex hasn't trusted {} yet", api.display());
    assert!(out.out.contains(&want), "{}", out.out);
    assert!(
        out.out
            .contains("      (yes: trust the main clone in Codex's config.toml)\n"),
        "{}",
        out.out
    );
    assert!(!t.path().join(".codex").exists(), "nothing written");
}

#[test]
fn create_dry_run_shows_the_plan_and_changes_nothing() {
    let (t, sys, api) = with_clone();
    let out = yo(&sys, &api, &["--dry-run", "feat", "do it"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let wt = api.with_file_name("api-worktrees").join("feat");
    for want in [
        "dry run: would\n".to_string(),
        "  - fetch origin/main\n".to_string(),
        format!(
            "  - create worktree {} on feat (new, from origin/main)\n",
            wt.display()
        ),
        "  - record the session in the ledger as src__api-worktrees__feat\n".to_string(),
        format!("  - open [feat] in {}\n", wt.display()),
        "  - pre-trust the worktree in ~/.claude.json\n".to_string(),
        format!(
            "      YO_SESSION_KEY='src__api-worktrees__feat' claude --permission-mode auto --settings {} --name feat --session-id 11111111-2222-4333-8444-555555555555 'do it (FYI, your codename for this session is \"Plucky Gary\"",
            t.path().join(".local/state/yo/settings/api.json").display()
        ),
        "dry run: nothing changed.\n".to_string(),
    ] {
        assert!(out.out.contains(&want), "missing {want:?} in:\n{}", out.out);
    }
    assert!(!t.path().join(".local").exists());
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "fetch" || a == "worktree"))
    );
}

#[test]
fn a_mistyped_command_starts_nothing_and_dashes_start_it_anyway() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    for typo in [
        &["setpu"][..],
        &["dwon", "a message"],
        &["--dry-run", "sesions"],
    ] {
        let out = yo(&sys, &api, typo);
        assert_eq!(out.code, 1, "{typo:?}: {}", out.out);
        let name = typo.iter().find(|a| !a.starts_with('-')).unwrap();
        assert!(
            out.err.contains(&format!("use `yo -- {name}`")),
            "{}",
            out.err
        );
    }
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "fetch" || a == "worktree")),
        "nothing ran"
    );
    assert!(!t.path().join(".local").exists(), "nothing written");
    assert!(
        yo(&sys, &api, &["setpu"])
            .err
            .contains("'setpu' looks like `yo setup`")
    );

    let out = yo(&sys, &api, &["--dry-run", "--", "setpu"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(out.out.contains("--name setpu "), "{}", out.out);
    let out = yo(&sys, &api, &["--dry-run", "--tab", "dwon"]);
    assert_eq!(out.code, 0, "{}", out.err);
}

#[test]
fn runner_flag_is_checked_recorded_and_always_creates() {
    let err = Cli::from_args(["yo", "--runner=kitty", "feat"]).unwrap_err();
    assert!(err.to_string().contains("one of tmux, iterm"), "{err}");

    // The runner that isn't the default (the fake is macOS), so a dropped
    // flag shows.
    let other = "tmux";
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let out = yo(&sys, &api, &[&format!("--runner={other}"), "--here", "-"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json"),
    )
    .unwrap();
    assert!(rec.contains(&format!(r#""runner": "{other}""#)), "{rec}");

    // A flag: a new session named feat, not the one the ledger has.
    let (_t, sys, api, _wt) = with_session();
    let reach = yo(&sys, &api, &["--dry-run", "feat"]);
    assert!(reach.out.contains("resuming feat"), "{}", reach.out);
    let out = yo(&sys, &api, &["--dry-run", "--runner=tmux", "feat"]);
    assert!(!out.out.contains("resuming feat"), "{}", out.out);
    // Planning a new one, it finds feat's worktree already there.
    assert!(
        out.err.contains("worktree path already exists"),
        "{}",
        out.err
    );
}

#[test]
fn a_live_session_found_by_its_name_is_reached_through_its_records_runner() {
    let (_t, sys, home) = live_states();
    // done's Claude name is its yo name, so it's found live (step 3),
    // and its record says tmux.
    let wt = home.join("src/api-worktrees/done");
    fs::write(
        home.join(".claude/sessions/42.json"),
        format!(
            r#"{{"pid": 42, "sessionId": "s-done", "name": "done", "cwd": "{}", "status": "idle", "statusUpdatedAt": 6400000}}"#,
            wt.display()
        ),
    )
    .unwrap();
    fs::write(
        home.join(".local/state/yo/sessions/src__api-worktrees__done.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "s-done", "name": "done", "repo": "api", "harness": "claude", "runner": "tmux", "tab": "@1"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    sys.add_process(42, "claude", Some("ttys004"));
    sys.answer_ok(
        "tmux",
        &[
            "list-panes",
            "-a",
            "-F",
            "#{pane_tty}\t#{pane_id}\t#{window_id}\t#{session_name}\t#{pane_pid}\t#{@yo-session}\t#{@yo-title}",
        ],
        "/dev/ttys004\t%2\t@1\tyo\t40\t\tdone\n",
    );
    sys.answer_ok(
        "tmux",
        &["list-clients", "-F", "#{client_activity}\t#{client_name}"],
        "1\t/dev/ttys050\n",
    );
    sys.answer_ok(
        "tmux",
        &["switch-client", "-c", "/dev/ttys050", "-t", "%2"],
        "",
    );
    let out = yo(&sys, &home, &["done"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("done is running (pid 42): brought its tab forward"),
        "{}",
        out.out
    );
    assert!(
        !sys.calls().iter().any(|c| c.program == "osascript"),
        "reached through iTerm"
    );
}

#[test]
fn a_repo_keyed_near_a_command_is_still_a_repo() {
    let (t, sys, api) = with_clone();
    fs::write(
        t.path().join(".config/yo/config.json"),
        format!(
            r#"{{"repos": {{"dwon": {{"path": "{}"}}}}}}"#,
            api.display()
        ),
    )
    .unwrap();
    let out = yo(&sys, t.path(), &["--dry-run", "dwon", "feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(!out.err.contains("looks like"), "{}", out.err);
    assert!(out.out.contains("--name feat "), "{}", out.out);
}

#[test]
fn create_with_a_dry_launch() {
    let (_t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let a = api.display().to_string();
    let wt = api.with_file_name("api-worktrees").join("feat");
    sys.answer_ok("git", &["-C", &a, "fetch", "origin", "main"], "");
    sys.answer_ok(
        "git",
        &[
            "-C",
            &a,
            "worktree",
            "add",
            "-b",
            "feat",
            &wt.to_string_lossy(),
            "origin/main",
        ],
        "",
    );
    let out = yo(&sys, &api, &["feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .starts_with("==> fetching origin/main\n==> creating worktree: ")
    );
    assert!(out.out.contains("        codename: Plucky Gary\n"));
    assert!(out.out.contains(&format!(
        "dry launch: [feat] in {}\n  YO_SESSION_KEY=",
        wt.display()
    )));
    assert!(out.out.ends_with("==> ready.\n"));
}

#[test]
fn create_in_the_background_with_a_dry_launch() {
    let (_t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let a = api.display().to_string();
    let wt = api.with_file_name("api-worktrees").join("feat");
    sys.answer_ok("git", &["-C", &a, "fetch", "origin", "main"], "");
    sys.answer_ok(
        "git",
        &[
            "-C",
            &a,
            "worktree",
            "add",
            "-b",
            "feat",
            &wt.to_string_lossy(),
            "origin/main",
        ],
        "",
    );
    // --runner=bg is --bg.
    let out = yo(&sys, &api, &["--runner=bg", "feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(out.out.contains(&format!(
        "==> dry start in the background: [feat] in {}\n        env -u CLAUDECODE ",
        wt.display()
    )));
    assert!(
        out.out.contains(" claude --permission-mode auto --bg "),
        "{}",
        out.out
    );
    assert!(!out.out.contains("dry launch:"), "{}", out.out);
    assert!(out.out.ends_with("==> ready.\n"));
    // A runner it doesn't know.
    let err = crate::cli::Cli::from_args(["yo", "--runner=nope", "feat2"]).unwrap_err();
    assert!(err.to_string().contains("one of tmux, iterm, bg"), "{err}");
}

#[test]
fn the_session_hook_updates_its_record_and_never_fails() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let a = api.display().to_string();
    let wt = api.with_file_name("api-worktrees").join("feat");
    sys.answer_ok("git", &["-C", &a, "fetch", "origin", "main"], "");
    sys.answer_ok(
        "git",
        &[
            "-C",
            &a,
            "worktree",
            "add",
            "-b",
            "feat",
            &wt.to_string_lossy(),
            "origin/main",
        ],
        "",
    );
    assert_eq!(yo(&sys, &api, &["feat"]).code, 0);
    // The worktree is the fake's: make it real for the record's checks.
    fs::create_dir_all(&wt).unwrap();
    sys.set_env("YO_SESSION_KEY", "src__api-worktrees__feat");
    let cwd = wt.display();
    yo_core::events::hook(
        sys.clone(),
        None,
        &format!(
            r#"{{"hook_event_name": "SessionStart", "session_id": "new-id", "cwd": "{cwd}"}}"#
        ),
    );
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/src__api-worktrees__feat.json"),
    )
    .unwrap();
    assert!(rec.contains(r#""sessionId": "new-id""#), "{rec}");
    for junk in ["", "{", "null", r#"{"session_id": "a b"}"#] {
        yo_core::events::hook(sys.clone(), None, junk);
        yo_core::events::hook(sys.clone(), Some("codex"), junk);
    }
    // The same end, as Claude sends it (a closed tab) and as Codex's hook
    // does: only Codex's is a deliberate end.
    let end = format!(
        r#"{{"hook_event_name": "SessionEnd", "session_id": "new-id", "cwd": "{cwd}", "reason": "other"}}"#
    );
    let rec = || {
        fs::read_to_string(
            t.path()
                .join(".local/state/yo/sessions/src__api-worktrees__feat.json"),
        )
        .unwrap()
    };
    yo_core::events::hook(sys.clone(), None, &end);
    assert!(!rec().contains("endedAt"), "{}", rec());
    yo_core::events::hook(sys.clone(), Some("codex"), &end);
    assert!(rec().contains("endedAt"), "{}", rec());
}

#[test]
fn yo_name_resumes_a_ready_session_and_refuses_an_ambiguous_one() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let wt = api.with_file_name("api-worktrees").join("feat");
    fs::create_dir_all(&wt).unwrap();
    let ledger = t.path().join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    let rec = |id: &str, name: &str| {
        format!(
            r#"{{"worktree": "{}", "sessionId": "{id}", "name": "{name}", "repo": "api", "title": "feat"}}"#,
            wt.display()
        )
    };
    fs::write(
        ledger.join("a.json"),
        rec("abcdef12-0000-4000-8000-000000000000", "feat"),
    )
    .unwrap();
    let out = yo(&sys, &api, &["feat", "keep going"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(out.out.starts_with(&format!(
        "==> resuming feat (abcdef12-0000-4000-8000-000000000000) in {}\n",
        wt.display()
    )));
    assert!(
        out.out
            .contains("--name feat --resume abcdef12-0000-4000-8000-000000000000 'keep going'\n")
    );
    assert!(out.out.ends_with("==> ready.\n"));

    fs::write(
        ledger.join("b.json"),
        rec("abcdef12-1111-4000-8000-000000000000", "feat"),
    )
    .unwrap();
    let out = yo(&sys, &api, &["feat"]);
    assert_eq!(out.code, 1);
    assert!(
        out.err
            .starts_with("yo: ambiguous: 2 sessions match 'feat'\n"),
        "{}",
        out.err
    );
    // The rows that tell them apart, by session id.
    let header = out.err.lines().nth(1).unwrap();
    assert!(header.contains("SESSION-ID"), "{}", out.err);
    assert!(
        out.err
            .ends_with("yo: be more specific (use the session id)\n")
    );
    // Nothing was created.
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "worktree"))
    );
}

/// A ledger with one ready session, `feat`, and a transcript for an id the
/// ledger doesn't have.
fn with_session() -> (
    TempDir,
    Arc<FakeSys>,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    let wt = api.with_file_name("api-worktrees").join("feat");
    fs::create_dir_all(&wt).unwrap();
    let ledger = t.path().join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    fs::write(
        ledger.join("src__api-worktrees__feat.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "abcdef12-0000-4000-8000-000000000000", "name": "feat", "repo": "api", "title": "feat"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    let proj = t.path().join(".claude/projects/-x");
    fs::create_dir_all(&proj).unwrap();
    fs::write(
        proj.join("11111111-2222-4333-8444-555555555555.jsonl"),
        format!("{{\"cwd\": \"{}\"}}\n", api.display()),
    )
    .unwrap();
    (t, sys, api, wt)
}

#[test]
fn resume_by_name_prefix_and_transcript() {
    let (t, sys, api, wt) = with_session();
    for q in ["feat", "abcdef12", &wt.display().to_string()] {
        let out = yo(&sys, &api, &["resume", q]);
        assert_eq!(out.code, 0, "{q}: {}", out.err);
        assert!(
            out.out
                .contains("--resume abcdef12-0000-4000-8000-000000000000\n"),
            "{}",
            out.out
        );
        assert!(out.out.ends_with("==> ready.\n"));
    }
    // Known only from its transcript: recorded, then resumed.
    let out = yo(
        &sys,
        &api,
        &["resume", "11111111-2222-4333-8444-555555555555"],
    );
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json")
            .is_file()
    );
    let out = yo(&sys, &api, &["resume", "nosuch"]);
    assert_eq!(
        out.err,
        "yo: no session matches 'nosuch' (yo sessions lists them)\n"
    );
    fs::remove_dir_all(&wt).unwrap();
    let out = yo(&sys, &api, &["resume", "feat"]);
    assert!(
        out.err.starts_with("yo: feat's directory is gone"),
        "{}",
        out.err
    );
}

#[test]
fn resume_all_dry_and_not() {
    let (_t, sys, api, _wt) = with_session();
    let out = yo(&sys, &api, &["resume-all", "--dry-run"]);
    assert!(
        out.out
            .starts_with("would resume: feat (abcdef12-0000-4000-8000-000000000000) in ")
    );
    assert!(out.out.ends_with("==> 1 session(s) would be resumed\n"));
    assert!(sys.calls().iter().all(|c| c.program != "osascript"));
    let out = yo(&sys, &api, &["resume-all"]);
    assert!(out.out.contains("dry launch: [feat]"), "{}", out.out);
    assert!(out.out.ends_with("==> resumed 1 session(s)\n"));
}

#[test]
fn adopt_inside_tmux_records_its_window_and_runner() {
    let (t, sys, api, _wt) = with_session();
    sys.set_env(
        "CLAUDE_CODE_SESSION_ID",
        "11111111-2222-4333-8444-555555555555",
    );
    sys.set_env("TMUX", "/tmp/tmux-501/default,1,0");
    sys.set_env("TMUX_PANE", "%4");
    let tmux = |args: &[&str], out: &str| {
        let mut a = vec!["-S", "/tmp/tmux-501/default"];
        a.extend_from_slice(args);
        sys.answer_ok("tmux", &a, out);
    };
    tmux(
        &["display-message", "-p", "-t", "%4", "#{@yo-title}"],
        "Mine\n",
    );
    tmux(
        &["display-message", "-p", "-t", "%4", "#{window_id}"],
        "@3\n",
    );
    let out = yo(&sys, &api, &["adopt"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json"),
    )
    .unwrap();
    // Its window is tmux's, so the record says so, or it'd read as iTerm's.
    assert!(rec.contains(r#""runner": "tmux""#), "{rec}");
    assert!(rec.contains(r#""tab": "@3""#), "{rec}");
    assert!(rec.contains(r#""title": "Mine""#), "{rec}");
}

#[test]
fn adopt_forget_and_title() {
    let (t, sys, api, _wt) = with_session();
    let out = yo(&sys, &api, &["adopt"]);
    assert!(out.err.starts_with("yo: no session id"), "{}", out.err);
    sys.set_env(
        "CLAUDE_CODE_SESSION_ID",
        "11111111-2222-4333-8444-555555555555",
    );
    let out = yo(&sys, &api, &["adopt", "--title", "Mine"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .starts_with("==> recorded: Mine\n        session: 11111111")
    );
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json"),
    )
    .unwrap();
    assert!(rec.contains(r#""title": "Mine""#), "{rec}");

    let out = yo(&sys, &api, &["forget", "feat"]);
    assert_eq!(
        out.out,
        "forgot feat (abcdef12-0000-4000-8000-000000000000); its transcript and directory are untouched\n"
    );
    assert!(
        yo(&sys, &api, &["forget", "feat"])
            .err
            .starts_with("yo: no single session")
    );

    let out = yo(&sys, &api, &["title", "x"]);
    assert_eq!(
        out.err,
        "yo: not inside a tmux or iTerm2 session — no tab to retitle\n"
    );
    sys.set_env("ITERM_SESSION_ID", "w0t1p0:UUID");
    let out = yo(&sys, &api, &["title", "x"]);
    assert_eq!(out.err, "yo: couldn't find this session's iTerm2 tab\n");
    let c = sys.calls().into_iter().last().unwrap();
    assert_eq!(c.args, ["-", "UUID", "x"]);
}

/// A resume run from the pane the session ran in: yo says so, and the
/// detached `yo` it starts types the command there once it has exited.
#[test]
fn resume_from_its_own_old_pane_types_there_once_yo_is_done() {
    let (t, sys, api, _wt) = with_session();
    sys.set_env("YO_DRY_LAUNCH", "");
    let key = "src__api-worktrees__feat";
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-", key], "A\t/dev/ttys001\tpty-W/40\n");
    let tty = Some("ttys001");
    sys.add_process(10, "login", tty);
    sys.set_command(10, "/usr/bin/login -fpl me");
    sys.add_child(11, "-zsh", tty, 10);
    sys.add_child(yo_core::fake::FAKE_PID, "yo", tty, 11);
    sys.set_foreground("ttys001", yo_core::fake::FAKE_PID);
    let out = yo(&sys, &api, &["resume", "feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("==> reopening 'feat' here, once yo is done\n"),
        "{}",
        out.out
    );
    // The record has the reused pane's tab.
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let rec = fs::read_to_string(rec).unwrap();
    assert!(rec.contains(r#""tab": "pty-W/40""#), "{rec}");

    // What it started, run: that yo has exited, and the shell is back.
    let spawned = sys.spawned().pop().unwrap();
    sys.procs()
        .signal(yo_core::fake::FAKE_PID, yo_core::sys::Signal::Term);
    sys.set_foreground("ttys001", 11);
    let args: Vec<&str> = spawned.args.iter().map(String::as_str).collect();
    // `_type-in-pane --runner=iterm -- PID TTY`, then the script's own.
    assert_eq!(args[..3], ["_type-in-pane", "--runner=iterm", "--"]);
    let (line, script_args) = args[5..].split_last().unwrap();
    // Clear of keys pressed there meanwhile.
    let line = format!("\u{15}\u{15}{line}");
    let typed = [&["-"], script_args, &[line.as_str()]].concat();
    sys.answer_ok("osascript", &typed, "ok\n");
    let out = yo(&sys, &api, &args);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(sys.calls().iter().any(|c| c.args == typed));
    assert!(typed.last().unwrap().contains("--resume abcdef12-"));

    // A config broken after the resume doesn't stop it: the helper types
    // without loading it.
    let broken = t.path().join("broken.json");
    fs::write(&broken, "{ not json").unwrap();
    sys.set_env("YO_CONFIG", &broken.to_string_lossy());
    let before = sys.calls().iter().filter(|c| c.args == typed).count();
    let out = yo(&sys, &api, &args);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        sys.calls().iter().filter(|c| c.args == typed).count(),
        before + 1
    );
    sys.set_env("YO_CONFIG", "");

    // Started by a yo from before `--runner`: the default runner types it.
    let older: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| *a != "--runner=iterm")
        .collect();
    let before = sys.calls().iter().filter(|c| c.args == typed).count();
    let out = yo(&sys, &api, &older);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        sys.calls().iter().filter(|c| c.args == typed).count(),
        before + 1
    );
}

/// A resume from elsewhere into the session's idle pane says so; a dry run
/// says it may, unless told where to go.
#[test]
fn resume_into_its_old_tab_is_said() {
    let (_t, sys, api, _wt) = with_session();
    let may = ", in the tab it ran in if that's still open and free\n";
    let out = yo(&sys, &api, &["feat", "--dry-run"]);
    assert!(out.out.contains(may), "{}{}", out.out, out.err);

    sys.set_env("YO_DRY_LAUNCH", "");
    let key = "src__api-worktrees__feat";
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-", key], "A\t/dev/ttys001\tpty-W/40\n");
    let tty = Some("ttys001");
    sys.add_process(10, "login", tty);
    sys.set_command(10, "/usr/bin/login -fpl me");
    sys.add_child(11, "-zsh", tty, 10);
    sys.set_foreground("ttys001", 11);
    // Unanswered, the typing fails; then answer just what was asked.
    yo(&sys, &api, &["resume", "feat"]);
    let typed = sys
        .calls()
        .into_iter()
        .find(|c| c.args.len() == 5 && c.args[1] == "A")
        .unwrap()
        .args;
    let typed: Vec<&str> = typed.iter().map(String::as_str).collect();
    sys.answer_ok("osascript", &typed, "ok\n");
    let out = yo(&sys, &api, &["resume", "feat"]);
    assert!(
        out.out
            .contains("==> reopened 'feat' in the tab it ran in\n"),
        "{}{}",
        out.out,
        out.err
    );
}

#[test]
fn adopt_marks_its_pane_with_the_record() {
    let (_t, sys, api, _wt) = with_session();
    sys.set_env("ITERM_SESSION_ID", "w0t1p0:UUID");
    let id = "11111111-2222-4333-8444-555555555555";
    sys.set_env("CLAUDE_CODE_SESSION_ID", id);
    let out = yo(&sys, &api, &["adopt"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let key = format!("id-{id}");
    assert!(
        sys.calls()
            .iter()
            .any(|c| c.program == "osascript" && c.args == ["-", "UUID", &key])
    );
}

/// Every file under `dir`, with its contents.
fn snapshot(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut v = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else {
                v.push((p.clone(), fs::read(&p).unwrap()));
            }
        }
    }
    v.sort();
    v
}

#[test]
fn down_dry_run_shows_what_it_would_do_and_changes_nothing() {
    let (t, sys, api, wt) = with_session();
    let (a, w) = (api.display().to_string(), wt.display().to_string());
    sys.answer_ok("git", &["-C", &w, "rev-parse", "--show-toplevel"], &w);
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--git-common-dir"],
        &format!("{a}/.git"),
    );
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--abbrev-ref", "HEAD"],
        "feat",
    );
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], "");
    sys.answer_ok(
        "git",
        &["-C", &w, "log", "--oneline", "origin/main..HEAD"],
        "abc1 work\n",
    );
    let before = snapshot(t.path());

    let out = yo(&sys, &wt, &["down", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    for want in [
        "  repo:     api\n".to_string(),
        format!("  worktree: {w}\n"),
        "  branch:   feat   (KEPT — not deleted)\n".to_string(),
        "  *   commits not on origin/main (preserved on branch 'feat'):\n        abc1 work\n"
            .to_string(),
    ] {
        assert!(out.out.contains(&want), "missing {want:?} in:\n{}", out.out);
    }
    assert!(
        out.out.ends_with("dry run: nothing changed.\n"),
        "{}",
        out.out
    );
    assert_eq!(snapshot(t.path()), before);
    let removes = || {
        sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|x| x == "remove" || x == "prune"))
    };
    assert!(!removes());

    // --yes runs it: the worktree's removal (git is the fake's, so the
    // directory stays) and the record dropped.
    sys.answer_ok("git", &["-C", &a, "worktree", "remove", &w], "");
    let out = yo(&sys, &wt, &["down", "--yes"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(removes());
    assert!(
        !t.path()
            .join(".local/state/yo/sessions/src__api-worktrees__feat.json")
            .exists()
    );
    assert!(
        out.out.contains("worktree removed; branch 'feat' kept."),
        "{}",
        out.out
    );
}

#[test]
fn down_from_a_shell_ends_the_session_in_its_tab() {
    let (t, sys, api, wt) = with_session();
    let (a, w) = (api.display().to_string(), wt.display().to_string());
    sys.answer_ok("git", &["-C", &w, "rev-parse", "--show-toplevel"], &w);
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--git-common-dir"],
        &format!("{a}/.git"),
    );
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], "");
    // The real runner: iTerm says which tab this shell is in.
    sys.set_env("YO_DRY_LAUNCH", "");
    sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");
    sys.answer_ok("osascript", &["-", "CLI"], "pty-W/40\n");
    // Its claude still runs (pid 77) in this tab, the one it was recorded in.
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"tab": "pty-W/40", "#, 1)).unwrap();
    let sessions = t.path().join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("77.json"),
        format!(
            r#"{{"pid": 77, "sessionId": "abcdef12-0000-4000-8000-000000000000", "cwd": "{w}"}}"#
        ),
    )
    .unwrap();
    sys.add_process(77, "claude", Some("ttys009"));
    let out = yo(&sys, &wt, &["down", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("\n  end its claude (pid 77), still running, and close this iTerm2 tab.\n"),
        "{}",
        out.out
    );
    assert!(sys.signals().is_empty());
    sys.answer_ok("git", &["-C", &a, "worktree", "remove", &w], "");
    let out = yo(&sys, &wt, &["down", "--yes"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("ended the claude session (pid 77)"),
        "{}",
        out.out
    );
    assert_eq!(sys.signals(), [(77, yo_core::sys::Signal::Hup)]);
}

#[test]
fn an_agents_home_dry_run_changes_nothing() {
    let (t, sys, api) = with_clone();
    fs::write(
        t.path().join(".config/yo/config.json"),
        format!(
            r#"{{"repos": {{"api": {{"path": "{}"}}}}, "agents": {{"cindy": {{"repo": "api"}}}}}}"#,
            api.display()
        ),
    )
    .unwrap();
    let agents = t.path().join(".claude/agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(agents.join("cindy.md"), "---\nname: cindy\n---\n").unwrap();
    let before = snapshot(t.path());
    for args in [
        &["cindy", "--dry-run"][..],
        &["agent", "cindy", "--dry-run"],
    ] {
        let out = yo(&sys, &api, args);
        assert_eq!(out.code, 0, "{args:?}: {}", out.err);
        // The fetch happens while planning, to check the agent is merged.
        assert!(
            out.out
                .starts_with("==> fetching origin/main\ndry run: would\n"),
            "{args:?}: {}",
            out.out
        );
        assert!(
            out.out.ends_with("dry run: nothing changed.\n"),
            "{}",
            out.out
        );
    }
    assert_eq!(snapshot(t.path()), before);
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "worktree" || a == "osascript"))
    );
}

#[test]
fn reaching_a_guest_session_dry_neither_clones_nor_registers() {
    let (t, sys, api, _) = with_session();
    let wt = t.path().join("dev/src/github.com/acme/lib-worktrees/fix");
    fs::create_dir_all(&wt).unwrap();
    fs::write(
        t.path().join(".local/state/yo/sessions/fix.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "abcdef12-1111-4000-8000-000000000000", "name": "fix", "repo": "lib", "guest": "acme/lib"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    let before = snapshot(t.path());
    let out = yo(&sys, &api, &["fix", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        format!(
            "dry run: acme/lib isn't registered; yo would clone it to {} and register it as a guest, then plan the session\ndry run: nothing changed.\n",
            t.path().join("dev/src/github.com/acme/lib").display()
        )
    );
    assert_eq!(snapshot(t.path()), before);
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.args.iter().any(|a| a == "clone"))
    );
}

/// A sandbox where git, jq and gh are there, and iTerm2 has its Claude
/// Code workgroup but not yo's.
fn setup_sandbox() -> (TempDir, Arc<FakeSys>) {
    let (t, sys) = sandbox(None);
    for tool in ["git", "jq", "gh"] {
        sys.answer_ok(tool, &["--version"], "1");
    }
    sys.answer_ok(
        "osascript",
        &["-l", "JavaScript", "-"],
        r#"{"workgroups": "[{\"uniqueIdentifier\":\"builtin.claudeCode\",\"sessions\":[]}]"}"#,
    );
    sys.answer_ok("date", &["+%Y%m%d_%H%M%S"], "20261126_101500");
    (t, sys)
}

#[test]
fn setup_dry_run_says_each_step_and_writes_nothing() {
    let (t, sys) = setup_sandbox();
    let out = yo(&sys, t.path(), &["setup", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "==> setting up yo, from copies built into this yo
dry run: nothing will be written
  copy    ~/.config/yo/claude-settings.json
  copy    ~/.config/yo/statusline.sh
  copy    ~/.claude/skills/yo-adopt
  copy    ~/.claude/skills/yo-down
  copy    ~/.claude/skills/yo-title
  create  ~/.config/yo/config.json (no repos yet)
  add     iTerm2 workgroup 'yo' (the session, and a shell as 'CLI')
          (the workgroups as they were: ~/.config/yo/iterm-workgroups.bak-20261126-101500.json)
  record  ~/.local/state/yo/setup.json (what setup installed)
dry run: nothing changed.
"
    );
    assert_eq!(fs::read_dir(t.path()).unwrap().count(), 0);
    assert!(!sys.calls().iter().any(|c| c.program == "defaults"));
}

/// With yo's workgroup there: setup says so, and uninstalling takes it out.
#[test]
fn setup_with_the_yo_workgroup_and_uninstalling_it() {
    let (t, sys) = setup_sandbox();
    sys.answer_ok(
        "osascript",
        &["-l", "JavaScript", "-"],
        r#"{"peer": true, "workgroups": "[{\"uniqueIdentifier\":\"yo\",\"sessions\":[]}]"}"#,
    );
    let out = yo(&sys, t.path(), &["setup", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("\n  ok      iTerm2 workgroup 'yo'\n"),
        "{}",
        out.out
    );

    let out = yo(&sys, t.path(), &["setup", "--dry-run", "--uninstall"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "\n  rm      iTerm2 workgroup 'yo'
          (the workgroups as they were: ~/.config/yo/iterm-workgroups.bak-20261126-101500.json)\n"
        ),
        "{}",
        out.out
    );
    assert!(!sys.calls().iter().any(|c| c.program == "defaults"));
}

/// A yo workgroup whose shell has no profile, as an older yo added it:
/// setup says it would update it, and writes nothing on a dry run.
#[test]
fn setup_dry_run_updates_an_older_yo_workgroup() {
    let (t, sys) = setup_sandbox();
    sys.answer_ok(
        "osascript",
        &["-l", "JavaScript", "-"],
        r#"{"peer": true, "workgroups": "[{\"uniqueIdentifier\":\"yo\",\"sessions\":[{\"kind\":{\"kind\":\"peer\"}}]}]"}"#,
    );
    let out = yo(&sys, t.path(), &["setup", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "\n  update  iTerm2 workgroup 'yo' (the tab keeps its title on the shell)
          (the workgroups as they were: ~/.config/yo/iterm-workgroups.bak-20261126-101500.json)\n"
        ),
        "{}",
        out.out
    );
    assert!(!sys.calls().iter().any(|c| c.program == "defaults"));
}

/// yo mcp: offered for each installed harness, added with --mcp, kept,
/// and taken out.
#[test]
fn setup_and_yo_mcp() {
    let (t, sys) = setup_sandbox();
    sys.answer_ok("claude", &["--version"], "2.1.335");
    let out = yo(&sys, t.path(), &["setup", "--dry-run", "--no-iterm"]);
    assert!(
        out.out.contains(
            "    not added: yo mcp, for claude (setup asks at a terminal; --mcp adds it)\n"
        ),
        "{}",
        out.out
    );
    let before = fs::read_to_string(t.path().join(".claude.json")).ok();
    let out = yo(
        &sys,
        t.path(),
        &["setup", "--dry-run", "--no-iterm", "--mcp"],
    );
    assert!(
        out.out.contains(
            "  mcp     ~/.claude.json (yo mcp among claude's MCP servers; the rest kept)\n"
        ),
        "{}",
        out.out
    );
    assert!(!out.out.contains("not added: yo mcp"), "{}", out.out);
    assert_eq!(
        fs::read_to_string(t.path().join(".claude.json")).ok(),
        before,
        "a dry run writes nothing"
    );
    let out = yo(&sys, t.path(), &["setup", "--no-iterm", "--mcp"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "  mcp     ~/.claude.json (yo mcp among claude's MCP servers; the rest kept)\n"
        ),
        "{}",
        out.out
    );
    assert!(
        !out.out.contains("codex"),
        "codex isn't installed: {}",
        out.out
    );
    let out = yo(&sys, t.path(), &["setup", "--no-iterm"]);
    assert!(
        out.out.contains("  ok      ~/.claude.json (has yo mcp)\n"),
        "{}",
        out.out
    );
    let out = yo(&sys, t.path(), &["setup", "--uninstall", "--no-iterm"]);
    assert!(
        out.out
            .contains("  unmcp   ~/.claude.json (dropping yo mcp from claude)\n"),
        "{}",
        out.out
    );
}

/// yo's Codex hook: offered when Codex is installed, shown in dry runs,
/// added with --hooks (still to be approved), kept, and taken out.
#[test]
fn setup_and_codex_hook() {
    let (t, sys) = setup_sandbox();
    sys.answer_ok("codex", &["--version"], "codex-cli 0.172.0");
    let out = yo(&sys, t.path(), &["setup", "--dry-run", "--no-iterm"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "    not added: yo's codex hooks (setup asks at a terminal; --hooks adds them)\n"
        ),
        "{}",
        out.out
    );
    let out = yo(
        &sys,
        t.path(),
        &["setup", "--dry-run", "--no-iterm", "--hooks"],
    );
    assert_eq!(out.code, 0, "{}", out.err);
    for want in [
        "  hook    ~/.codex/hooks.json (yo's codex hooks; the rest kept)\n",
        "  then    offer to open codex to approve yo's codex hooks\n",
    ] {
        assert!(out.out.contains(want), "{want}\n{}", out.out);
    }
    // The hooks are added; yo mcp, not asked for, is still to offer.
    assert!(
        !out.out.contains("not added: yo's codex hooks"),
        "{}",
        out.out
    );
    assert!(
        out.out.contains(
            "    not added: yo mcp, for codex (setup asks at a terminal; --mcp adds it)\n"
        ),
        "{}",
        out.out
    );
    assert!(
        !t.path().join(".codex").exists(),
        "a dry run writes nothing"
    );

    let out = yo(&sys, t.path(), &["setup", "--no-iterm", "--hooks"]);
    assert_eq!(out.code, 0, "{}", out.err);
    for want in [
        "  hook    ~/.codex/hooks.json (yo's codex hooks; the rest kept)\n",
        "yo: yo's codex hooks aren't approved yet, so codex stops at its hook review until they are: \
         run codex and approve them there (or run yo setup again)\n",
    ] {
        assert!(out.out.contains(want), "{want}\n{}", out.out);
    }
    assert!(
        fs::read_to_string(t.path().join(".codex/hooks.json"))
            .unwrap()
            .contains(" _session-hook codex")
    );
    // Once Codex has approved both, a plain run keeps them and says so.
    let hooks = t.path().join(".codex/hooks.json");
    fs::write(
        t.path().join(".codex/config.toml"),
        format!(
            "[hooks.state.\"{0}:session_end:0:0\"]\ntrusted_hash = \"sha256:x\"\n\
             [hooks.state.\"{0}:permission_request:0:0\"]\ntrusted_hash = \"sha256:y\"\n",
            hooks.display()
        ),
    )
    .unwrap();
    let out = yo(&sys, t.path(), &["setup", "--no-iterm"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("  ok      ~/.codex/hooks.json (has yo's hooks)\n"),
        "{}",
        out.out
    );
    assert!(!out.out.contains("approved"), "{}", out.out);

    let out = yo(&sys, t.path(), &["setup", "--uninstall"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("  unhook  ~/.codex/hooks.json (dropping yo's codex hooks)\n"),
        "{}",
        out.out
    );
    assert!(
        !fs::read_to_string(t.path().join(".codex/hooks.json"))
            .unwrap()
            .contains("_session-hook")
    );
}

#[test]
fn setup_then_uninstall() {
    let (t, sys) = setup_sandbox();
    let out = yo(&sys, t.path(), &["setup", "--no-iterm"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.ends_with(
            "done. Run yo setup again after upgrading yo.
next: register a repo with yo config add-repo <clone|owner/repo>
"
        ),
        "{}",
        out.out
    );
    assert!(t.path().join(".claude/skills/yo-down/SKILL.md").is_file());
    // The starting config, with no repos, is a config yo reads.
    let help = yo(&sys, t.path(), &["config", "show"]);
    assert_eq!(help.code, 0, "{}", help.err);
    assert_eq!(help.err, "");

    let again = yo(&sys, t.path(), &["setup", "--no-iterm"]);
    assert!(
        again
            .out
            .contains("  ok      ~/.config/yo/statusline.sh (up to date)\n")
    );
    assert!(!again.out.contains("next:"));

    let out = yo(&sys, t.path(), &["setup", "--uninstall"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "==> uninstalling yo's skills and settings
  rm      ~/.config/yo/claude-settings.json (yo's copy)
  rm      ~/.config/yo/statusline.sh (yo's copy)
  rm      ~/.claude/skills/yo-adopt (yo's copy)
  rm      ~/.claude/skills/yo-down (yo's copy)
  rm      ~/.claude/skills/yo-title (yo's copy)
  ok      ~/.config/yo/config.json (your config, left alone)
  rm      ~/.local/state/yo/setup.json (what setup installed)
done. Backups of anything rewritten end in .bak-<time>; yo itself stays (brew uninstall yo).
"
    );
    assert!(!t.path().join(".claude/skills/yo-down").exists());
}

#[test]
fn other_commands_say_when_setup_is_out_of_date() {
    let (t, sys) = setup_sandbox();
    yo(&sys, t.path(), &["setup", "--no-iterm"]);
    let m = t.path().join(".local/state/yo/setup.json");
    let text = fs::read_to_string(&m).unwrap();
    let skill = t
        .path()
        .join(".claude/skills/yo-down")
        .display()
        .to_string();
    // The skill as an older yo had it.
    let at = text.find(&format!("\"{skill}\": \"")).unwrap() + skill.len() + 5;
    let older = format!("{}0000000000000000{}", &text[..at], &text[at + 16..]);
    fs::write(&m, older).unwrap();
    let out = yo(&sys, t.path(), &["config", "path"]);
    assert_eq!(out.code, 0);
    assert!(
        out.err.contains("run yo setup to update them"),
        "{}",
        out.err
    );
    // Setup itself fixes it, and doesn't nag first.
    let fix = yo(&sys, t.path(), &["setup", "--no-iterm"]);
    assert_eq!(fix.err, "");
    assert_eq!(yo(&sys, t.path(), &["config", "path"]).err, "");
}

#[test]
fn setup_link_needs_a_checkout() {
    let (t, sys) = setup_sandbox();
    let out = yo(&sys, t.path(), &["setup", "--link", "nowhere"]);
    assert_eq!(out.code, 1);
    assert!(out.err.starts_with("yo: --link "), "{}", out.err);
}

/// Session `feat` running as pid 41 on ttys009, recorded in tab `pty-W/40`,
/// with iTerm running and showing `tabs` (its listing's lines).
fn tabless(tabs: &str) -> (TempDir, Arc<FakeSys>, std::path::PathBuf) {
    let (t, sys) = sandbox(Some(r#"{"repos": {"api": {"path": "~/src/api"}}}"#));
    let home = t.path();
    let wt = home.join("src/api-worktrees/feat");
    fs::create_dir_all(wt.join(".git")).unwrap();
    let ledger = home.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    fs::write(
        ledger.join("src__api-worktrees__feat.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "s-f", "name": "feat", "repo": "api", "tab": "pty-W/40"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    let sessions = home.join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("41.json"),
        format!(
            r#"{{"pid": 41, "sessionId": "s-f", "cwd": "{}"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    sys.add_process(41, "claude", Some("ttys009"));
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-"], tabs);
    (t, sys, wt)
}

#[test]
fn a_running_session_whose_tab_is_gone() {
    let (t, sys, _wt) = tabless("/dev/ttys003\tpty-W/27\n");
    let out = yo(&sys, t.path(), &["sessions"]);
    let rows: Vec<&str> = out.out.lines().collect();
    assert_eq!(
        rows[..2],
        [
            "STATE             NAME  REPO  HARNESS  SINCE  TITLE",
            "running (no tab)  feat  api   claude   -      -",
        ]
    );
    // The runner's own reason, once.
    assert!(
        out.out.contains(
            "(no tab) = still running, but its tab was closed (iTerm can leave a chat running when\n\
             its tab is closed showing CLI); end it with kill -HUP <pid> (yo sessions -o wide shows\n\
             it), then yo resume <name>\n"
        ),
        "{}",
        out.out
    );

    let out = yo(&sys, t.path(), &["resume", "feat"]);
    assert_eq!(
        out.err,
        "yo: feat is still running (pid 41), but its tab was closed; end it with kill -HUP 41, then yo resume feat\n"
    );

    // resume-all waits for it to exit, then says it didn't resume it.
    let out = yo(&sys, t.path(), &["resume-all"]);
    assert_eq!(
        out.out,
        "==> waiting for sessions whose tab just closed to exit\n\
         \n\
         NOT resumed: still running, though its tab was closed:\n  feat  (pid 41)\n\
         end each with kill -HUP <pid>, then yo resume <name>\n\
         \n\
         ==> resumed 0 session(s)\n"
    );
    let waited: std::time::Duration = sys.slept().iter().sum();
    assert_eq!(waited, std::time::Duration::from_secs(6));
}

#[test]
fn a_blocked_session_with_no_tab_still_needs_you() {
    let (t, sys, wt) = tabless("/dev/ttys003\tpty-W/27\n");
    fs::write(
        t.path().join(".claude/sessions/41.json"),
        format!(
            r#"{{"pid": 41, "sessionId": "s-f", "cwd": "{}", "status": "waiting", "waitingFor": "input needed"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    let out = yo(&sys, t.path(), &["sessions", "--needs-me"]);
    assert!(
        out.out.contains("\nneeds you: input (no tab)  feat  api "),
        "{}",
        out.out
    );
}

#[test]
fn a_running_session_in_a_tab_showing_another_member() {
    // Its terminal isn't listed, but its tab is: a workgroup showing CLI.
    let (t, sys, _wt) = tabless("/dev/ttys003\tpty-W/27\n/dev/ttys010\tpty-W/40\n");
    let out = yo(&sys, t.path(), &["sessions"]);
    assert!(
        out.out
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("running  feat "),
        "{}",
        out.out
    );
    let out = yo(&sys, t.path(), &["resume", "feat"]);
    assert_eq!(out.err, "yo: feat is already running (pid 41)\n");
}

#[test]
fn no_focus_types_the_message_and_leaves_the_tab_where_it_is() {
    let (t, sys, wt) = tabless("/dev/ttys009\tpty-W/27\n");
    let status = |s: &str| {
        fs::write(
            t.path().join(".claude/sessions/41.json"),
            format!(
                r#"{{"pid": 41, "sessionId": "s-f", "cwd": "{}", "status": {s}}}"#,
                wt.display()
            ),
        )
        .unwrap();
    };
    // At a permission prompt: refused, nothing typed.
    status(r#""waiting", "waitingFor": "permission prompt""#);
    let out = yo(&sys, t.path(), &["--no-focus", "--dry-run", "feat", "hi"]);
    assert_eq!(
        (out.code, out.err.as_str()),
        (
            1,
            "yo: feat is waiting on you (permission prompt), so yo didn't type your message: \
             unseen, its Enter could answer that. Bring its tab forward (yo NAME without --no-focus, or yo tui's Enter) and answer it first\n"
        ),
        "{}",
        out.out
    );

    // A status yo doesn't know: it can't tell, so the tab comes forward.
    status(r#""thinking-hard""#);
    let out = yo(&sys, t.path(), &["--no-focus", "--dry-run", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "==> yo can't tell whether feat is waiting on a prompt, so it types your message with its tab brought forward\n\
         dry run: would\n  \
         - bring forward the tab of pid 41 (/dev/ttys009), then type: hi\n\
         dry run: nothing changed.\n"
    );

    status(r#""idle""#);
    let out = yo(&sys, t.path(), &["--no-focus", "--dry-run", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "type into the tab of pid 41 (/dev/ttys009), without bringing it forward: hi"
        ),
        "{}",
        out.out
    );

    // A dry run delivers nothing, so logs no message.
    let none = yo(&sys, t.path(), &["messages"]);
    assert_eq!(none.out, "no messages in the event log\n", "{}", none.err);

    sys.answer_ok("osascript", &["-", "/dev/ttys009", "", "hi"], "typed\n");
    let out = yo(&sys, t.path(), &["--no-focus", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "feat is running (pid 41): typed your message into its tab, without bringing it forward"
        ),
        "{}",
        out.out
    );
    // Typed from a shell: from you, and nothing logged it received.
    let out = yo(&sys, t.path(), &["messages"]);
    assert_eq!(
        out.out,
        "WHEN  FROM  TO    VIA    STATE  TEXT\n\
         0s    you   feat  typed  sent   hi\n"
    );
    // Only the typing script ran: nothing was brought forward.
    let osa: Vec<_> = sys
        .calls()
        .into_iter()
        .filter(|c| c.program == "osascript" && c.args.len() == 4)
        .collect();
    assert_eq!(osa.len(), 1, "{osa:?}");
    assert_eq!(osa[0].args, ["-", "/dev/ttys009", "", "hi"]);

    let out = yo(&sys, t.path(), &["--no-focus", "feat"]);
    assert_eq!(
        out.err,
        "yo: --no-focus needs a message: it types one into a running session's tab without bringing the tab forward\n"
    );
    let out = yo(&sys, t.path(), &["--no-focus", "--dry-run", "nosuch", "hi"]);
    assert_eq!(
        out.err,
        "yo: --no-focus is for messaging a session; no session is named 'nosuch'\n"
    );
}

/// Agent cindy (repo api) and repo ops-home, each with its home session
/// recorded: cindy's running as pid 41 on ttys009, ops's as pid 42 on
/// ttys010, both idle, iTerm listing both tabs.
fn homes() -> (TempDir, Arc<FakeSys>) {
    let (t, sys) = sandbox(Some(
        r#"{"repos": {"api": {"path": "~/src/api"}, "ops-home": {"path": "~/src/ops", "mode": "here"}},
            "agents": {"cindy": {"repo": "api"}}}"#,
    ));
    let home = t.path();
    let ledger = home.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    let sessions = home.join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    for (dir, key, id, pid, tty, name) in [
        (
            "src/api-worktrees/agent-cindy",
            "cindy",
            "s-c",
            41,
            "ttys009",
            "cindy-home",
        ),
        ("src/ops", "ops", "s-o", 42, "ttys010", "ops-1"),
    ] {
        let d = home.join(dir);
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::write(
            ledger.join(format!("{key}.json")),
            format!(
                r#"{{"worktree": "{}", "sessionId": "{id}", "name": "{name}", "mode": "here"}}"#,
                d.display()
            ),
        )
        .unwrap();
        fs::write(
            sessions.join(format!("{pid}.json")),
            format!(
                r#"{{"pid": {pid}, "sessionId": "{id}", "cwd": "{}", "status": "idle"}}"#,
                d.display()
            ),
        )
        .unwrap();
        sys.add_process(pid, "claude", Some(tty));
    }
    fs::create_dir_all(home.join("src/api/.git")).unwrap();
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok(
        "osascript",
        &["-"],
        "/dev/ttys009\tpty-W/40\n/dev/ttys010\tpty-W/41\n",
    );
    (t, sys)
}

/// The relay's run (of Claude's `command`) for `text` to `to` answered
/// with a stream-json saying `SendMessage` to `to` with `text` came back
/// `success`.
fn answer_relay(
    sys: &Arc<FakeSys>,
    home: &Path,
    (to, command): (&str, &str),
    text: &str,
    success: bool,
) {
    let ctx = yo_core::Ctx::load(sys.clone(), home).unwrap();
    let to = yo_core::plan::RelayTo {
        name: to.to_string(),
        command: command.to_string(),
    };
    let cmd = yo_core::harness::claude::relay::command(&ctx, &to, text);
    let to = to.name.as_str();
    let call = serde_json::json!({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": "t1", "name": "SendMessage", "input": {"to": to, "message": text}}]}});
    let inner = serde_json::json!({"success": success, "message": format!("No agent named '{to}' is reachable.")});
    let result = serde_json::json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": inner.to_string()}]}]}});
    let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
    sys.answer_ok("env", &args, &format!("{call}\n{result}\n"));
}

#[test]
fn via_relay_sends_as_another_session() {
    let (t, sys, wt) = tabless("/dev/ttys003\tpty-W/27\n");
    fs::write(
        t.path().join(".claude/sessions/41.json"),
        format!(
            r#"{{"pid": 41, "sessionId": "s-f", "cwd": "{}", "name": "feat", "status": "idle"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    // By default it's typed, and relayed only if yo can't find its tab.
    let out = yo(&sys, t.path(), &["--dry-run", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "  - bring forward the tab of pid 41 (/dev/ttys009), then type: hi\n      \
             (if yo can't find its tab: relay it to feat)\n"
        ),
        "{}",
        out.out
    );
    let out = yo(&sys, t.path(), &["--via=relay", "--dry-run", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "dry run: would\n  - relay to feat, as another session's message: hi\ndry run: nothing changed.\n"
    );

    answer_relay(
        &sys,
        t.path(),
        ("feat", "claude --permission-mode auto"),
        "hi",
        true,
    );
    let out = yo(&sys, t.path(), &["--via=relay", "feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "==> feat: sending your message through the relay;\n        \
         delivered to feat with SendMessage, from yo-relay: it reads as another session's message, not yours\n"
    );
    let json = yo(&sys, t.path(), &["messages", "feat", "-o", "json"]);
    let got: serde_json::Value = serde_json::from_str(&json.out).unwrap();
    assert_eq!(
        got,
        serde_json::json!([{"ts": got[0]["ts"], "from": null, "from_session": null,
            "to": "feat", "to_session": null, "via": "relay", "state": "sent", "text": "hi"}])
    );

    // By default, a session whose tab yo can't find gets it relayed.
    let out = yo(&sys, t.path(), &["feat", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "==> feat is running (pid 41), but not in any iTerm2 tab yo can find, so yo relays your message;\n        \
             delivered to feat with SendMessage"
        ),
        "{}",
        out.out
    );
    // Unless it's to be typed or nothing.
    let out = yo(&sys, t.path(), &["--via=tab", "feat", "hi"]);
    assert!(
        out.out.contains("(your message was not delivered)"),
        "{}",
        out.out
    );

    // A name yo doesn't know is looked up by the relay, and a failed
    // delivery is an error.
    answer_relay(
        &sys,
        t.path(),
        ("elsewhere", "claude --permission-mode auto"),
        "hi",
        false,
    );
    let out = yo(&sys, t.path(), &["--via=relay", "elsewhere", "hi"]);
    assert_eq!(
        (out.code, out.err.as_str()),
        (
            1,
            "yo: your message was not delivered to elsewhere: SendMessage failed: No agent named 'elsewhere' is reachable.\n"
        ),
        "{}",
        out.out
    );
    assert!(
        out.out.starts_with(
            "==> yo has no session named elsewhere: the relay looks for a claude session of that name\n"
        ),
        "{}",
        out.out
    );

    for (args, err) in [
        (
            &["--via=relay", "feat"][..],
            "yo: --via=relay needs a message: the relay only carries one\n",
        ),
        (
            &["--via=relay", "--repo=api", "feat", "hi"][..],
            "yo: --via is for messaging a running session, not for starting one\n",
        ),
    ] {
        let out = yo(&sys, t.path(), args);
        assert_eq!((out.code, out.err.as_str()), (1, err), "{args:?}");
    }
}

#[test]
fn no_focus_reaches_an_agents_home_and_a_home_repo() {
    let (t, sys) = homes();
    for (args, pid, tty) in [
        (
            &["agent", "cindy", "--no-focus", "--dry-run", "hi"][..],
            41,
            "ttys009",
        ),
        (&["cindy", "--no-focus", "--dry-run", "hi"], 41, "ttys009"),
        (&["ops", "--no-focus", "--dry-run", "hi"], 42, "ttys010"),
    ] {
        let out = yo(&sys, t.path(), args);
        assert_eq!(out.code, 0, "{args:?}: {}", out.err);
        let want =
            format!("type into the tab of pid {pid} (/dev/{tty}), without bringing it forward: hi");
        assert!(out.out.contains(&want), "{args:?}: {}", out.out);
    }
    let out = yo(&sys, t.path(), &["agent", "cindy", "--no-focus"]);
    assert_eq!(
        out.err,
        "yo: --no-focus needs a message: it types one into a running session's tab without bringing the tab forward\n"
    );
}

#[test]
fn no_focus_wont_start_an_agents_home_or_a_home_repos_session() {
    let (t, sys) = homes();
    let ledger = t.path().join(".local/state/yo/sessions");
    fs::remove_file(ledger.join("cindy.json")).unwrap();
    fs::remove_file(ledger.join("ops.json")).unwrap();
    fs::remove_dir_all(t.path().join(".claude/sessions")).unwrap();
    let before = snapshot(t.path());
    for args in [
        &["agent", "cindy", "--no-focus", "--dry-run", "hi"][..],
        &["cindy", "--no-focus", "hi"],
    ] {
        let out = yo(&sys, t.path(), args);
        assert_eq!(
            out.err,
            "yo: Cindy's home has no session to message without bringing its tab forward; start it with `yo agent cindy`\n",
            "{args:?}"
        );
    }
    let out = yo(&sys, t.path(), &["ops", "--no-focus", "hi"]);
    assert_eq!(
        out.err,
        "yo: --no-focus is for messaging a session; ops's home has none. Start one with `yo ops 'message'`\n"
    );
    assert_eq!(snapshot(t.path()), before);
    assert!(!sys.calls().iter().any(|c| c.program == "osascript"));
}

#[test]
fn via_never_starts_or_resumes_a_session() {
    let (t, sys) = homes();
    let ledger = t.path().join(".local/state/yo/sessions");
    fs::remove_file(ledger.join("ops.json")).unwrap();
    fs::remove_dir_all(t.path().join(".claude/sessions")).unwrap();
    let before = snapshot(t.path());
    for (args, err) in [
        (
            &["--via=relay", "cindy", "hi"][..],
            "yo: cindy is an agent; --via=relay takes a running session's name (yo sessions lists them)\n",
        ),
        (
            &["--via=relay", "ops", "hi"],
            "yo: no session is running in ops's home for the relay to reach\n",
        ),
        (
            // Cindy's home is recorded, and stopped.
            &["--via=relay", "cindy-home", "hi"],
            "yo: cindy-home isn't running, and the relay reaches running sessions only; without --via, yo NAME 'text' resumes it with your message\n",
        ),
        (
            &["--via=tab", "ops", "hi"],
            "yo: --via is for messaging a running session; ops's home has none. Start one with `yo ops 'message'`\n",
        ),
        (
            &["--via=tab", "nosuch", "hi"],
            "yo: --via is for messaging a running session; no session is named 'nosuch'\n",
        ),
        (
            // An agent whose home is stopped: resumed without --via.
            &["--via=tab", "cindy", "hi"],
            "yo: Cindy's home isn't running, and --via=tab types into a running session's tab only; without --via, yo NAME 'text' resumes it with your message\n",
        ),
        (
            &["--via=tab", "cindy-home", "hi"],
            "yo: cindy-home isn't running, and --via=tab types into a running session's tab only; without --via, yo NAME 'text' resumes it with your message\n",
        ),
    ] {
        let out = yo(&sys, t.path(), args);
        assert_eq!(
            (out.code, out.err.as_str()),
            (1, err),
            "{args:?}: {}",
            out.out
        );
    }
    assert_eq!(snapshot(t.path()), before);
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.program == "osascript" || c.program == "env"),
        "{:?}",
        sys.calls()
    );
}

#[test]
fn via_wont_start_an_agents_home() {
    let (t, sys) = homes();
    fs::remove_file(t.path().join(".local/state/yo/sessions/cindy.json")).unwrap();
    let before = snapshot(t.path());
    let out = yo(&sys, t.path(), &["--via=tab", "cindy", "hi"]);
    assert_eq!(
        (out.code, out.err.as_str()),
        (
            1,
            "yo: Cindy's home has no running session for --via to reach; start it with `yo agent cindy`\n"
        ),
        "{}",
        out.out
    );
    assert_eq!(snapshot(t.path()), before);
    assert!(
        !sys.calls()
            .iter()
            .any(|c| c.program == "osascript" || c.args.iter().any(|a| a == "fetch")),
        "{:?}",
        sys.calls()
    );
}

#[test]
fn via_reaches_a_running_agents_home_and_a_live_home() {
    let (t, sys) = homes();
    // Named as Claude names them, so the relay could address them; ops's
    // session isn't in the ledger, only live.
    let sessions = t.path().join(".claude/sessions");
    for (pid, id, dir, name) in [
        (41, "s-c", "src/api-worktrees/agent-cindy", "cindy-home"),
        (42, "s-o", "src/ops", "ops-1"),
    ] {
        fs::write(
            sessions.join(format!("{pid}.json")),
            format!(
                r#"{{"pid": {pid}, "sessionId": "{id}", "cwd": "{}", "name": "{name}", "status": "idle"}}"#,
                t.path().join(dir).display()
            ),
        )
        .unwrap();
    }
    fs::remove_file(t.path().join(".local/state/yo/sessions/ops.json")).unwrap();

    // By default, relayed if its tab can't be found; --via=tab never.
    let out = yo(&sys, t.path(), &["--dry-run", "cindy", "hi"]);
    assert!(
        out.out
            .contains("(if yo can't find its tab: relay it to cindy-home)"),
        "{}",
        out.out
    );
    let out = yo(&sys, t.path(), &["--via=tab", "--dry-run", "cindy", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "dry run: would\n  - bring forward the tab of pid 41 (/dev/ttys009), then type: hi\ndry run: nothing changed.\n"
    );

    // A live session in a home, by the home's NAME.
    let out = yo(&sys, t.path(), &["--via=relay", "--dry-run", "ops", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert_eq!(
        out.out,
        "dry run: would\n  - relay to ops-1, as another session's message: hi\ndry run: nothing changed.\n"
    );
}

#[test]
fn a_codex_session_learns_its_id_and_resumes_by_it() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    sys.set_now(1_795_751_600); // 2026-11-27T03:53:20Z
    let out = yo(&sys, &api, &["--harness=codex", "--here", "-", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains(" codex --no-daemon -c 'developer_instructions="),
        "{}",
        out.out
    );
    assert!(!out.out.contains("--session-id"), "{}", out.out);
    let listed = yo(&sys, &api, &["sessions"]);
    assert!(
        listed.out.starts_with("STATE") && listed.out.contains("\nno-id "),
        "{}",
        listed.out
    );
    assert!(!listed.out.contains("waiting?"), "{}", listed.out);
    // Still no id half a minute on: likely stopped at a prompt in its tab.
    sys.set_now(1_795_751_631);
    let listed = yo(&sys, &api, &["sessions"]);
    assert!(listed.out.contains("\nwaiting? "), "{}", listed.out);
    assert!(
        listed.out.contains(
            "waiting? = no session id yet, a while after launch: Codex records a session once its first\n\
             message goes in, so its tab is likely stopped at a prompt (trust, hook review, login);\n\
             yo learns an agy session's only while it runs, so it may have quit\n"
        ),
        "{}",
        listed.out
    );

    // Codex records it once it starts.
    let id = "01a21b23-09e9-7f73-a7b7-d687bad4ff87";
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    fake.rollout(
        "2026/11/26",
        id,
        &api,
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    let listed = yo(&sys, &api, &["sessions", "-owide"]);
    assert!(listed.out.contains(id), "{}", listed.out);
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json"),
    )
    .unwrap();
    assert!(rec.contains(&format!(r#""sessionId": "{id}""#)), "{rec}");
    assert!(rec.contains(r#""harness": "codex""#), "{rec}");

    // Resumed on codex, with its message, by the id it learned.
    let out = yo(&sys, &api, &["resume", &id[..8]]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains(" codex resume --no-daemon -c 'developer_instructions="),
        "{}",
        out.out
    );
    assert!(out.out.contains(&format!(" {id}\n")), "{}", out.out);
    let out = yo(&sys, &api, &["resume", id, "--model=opus"]);
    assert_eq!(out.code, 0, "{}", out.err);
    // Agents aren't Codex's, and say so.
    let out = yo(&sys, &api, &["--harness=codex", "--agent=cindy", "x"]);
    assert_eq!(out.code, 1);
    assert_eq!(out.err, "yo: --agent: the codex harness has no agents\n");
}

#[test]
fn an_agy_session_learns_its_id_and_resumes_by_it() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    sys.set_now(1_795_751_600);
    let out = yo(
        &sys,
        &api,
        &[
            "--harness=agy",
            "--here",
            "--model=gemini-4-hydrogen-high",
            "-",
            "hi",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains(" agy --model gemini-4-hydrogen-high -i 'hi (FYI, your codename"),
        "{}",
        out.out
    );
    // In place, in a folder agy hasn't trusted: it'll ask.
    assert!(out.out.contains("agy will ask to trust"), "{}", out.out);
    let listed = yo(&sys, &api, &["sessions"]);
    assert!(listed.out.contains("\nno-id "), "{}", listed.out);

    // agy holds its conversation's lock where it runs, from the start.
    let id = "abc22e0e-131f-46eb-8186-b5ae98f3dc51";
    let presence = t.path().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&presence).unwrap();
    let lock = presence.join(format!("{id}.lock"));
    fs::File::create(&lock)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_795_751_602))
        .unwrap();
    sys.add_process(
        40,
        "/opt/homebrew/Caskroom/antigravity-cli/1.5.30,1/antigravity",
        Some("ttys004"),
    );
    sys.set_cwd(40, Some(&api));
    sys.hold_open(40, &lock);
    let listed = yo(&sys, &api, &["sessions", "-owide"]);
    assert!(listed.out.contains(id), "{}", listed.out);
    let rec = fs::read_to_string(
        t.path()
            .join(".local/state/yo/sessions/id-11111111-2222-4333-8444-555555555555.json"),
    )
    .unwrap();
    assert!(rec.contains(&format!(r#""sessionId": "{id}""#)), "{rec}");
    assert!(rec.contains(r#""harness": "agy""#), "{rec}");

    // Once it's quit (its lock left, unheld), resumed on agy in the same
    // conversation, with a message.
    sys.add_process(40, "zsh", Some("ttys004"));
    let out = yo(&sys, &api, &["resume", &id[..8]]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(&format!(" agy --conversation {id}\n")),
        "{}",
        out.out
    );
    let out = yo(&sys, &api, &[&id[..8], "and now?"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains(&format!(" agy --conversation {id} -i 'and now?'\n")),
        "{}",
        out.out
    );
}

#[test]
fn a_dry_run_leaves_a_codex_record_waiting_for_its_id() {
    let (t, sys, api) = with_clone();
    sys.set_env("YO_DRY_LAUNCH", "1");
    sys.set_now(1_795_751_600);
    let out = yo(&sys, &api, &["--harness=codex", "--here", "-", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    let id = "01a21b23-09e9-7f73-a7b7-d687bad4ff87";
    fake.rollout(
        "2026/11/26",
        id,
        &api,
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    let state = t.path().join(".local/state");
    let before = snapshot(&state);
    for args in [
        &["--dry-run", "x"][..],
        &["resume-all", "--dry-run"],
        &["sweep"],
    ] {
        let out = yo(&sys, &api, args);
        assert_eq!(out.code, 0, "{args:?}: {}", out.err);
        assert_eq!(snapshot(&state), before, "{args:?} wrote to the ledger");
    }
    // Anything that isn't a dry run learns it.
    assert!(yo(&sys, &api, &["sessions", "-owide"]).out.contains(id));
    assert_ne!(snapshot(&state), before);
}

#[test]
fn adopt_inside_codex() {
    let (t, sys, api) = with_clone();
    let id = "01a21b23-09e9-7f73-a7b7-d687bad4ff87";
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    fake.rollout(
        "2026/11/26",
        id,
        &api,
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    sys.set_env("CODEX_THREAD_ID", id);
    let out = yo(&sys, &api, &["adopt"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(&format!("        session: {id}\n")),
        "{}",
        out.out
    );
    let rec = fs::read_to_string(
        t.path()
            .join(format!(".local/state/yo/sessions/id-{id}.json")),
    )
    .unwrap();
    assert!(rec.contains(r#""harness": "codex""#), "{rec}");

    // Outside any session, --session-id goes to the harness a session here
    // would run on.
    let (t, sys, api) = with_clone();
    sys.set_env("YO_HARNESS", "codex");
    let out = yo(&sys, &api, &["adopt", "--session-id", id]);
    assert_eq!(out.code, 0, "{}", out.err);
    let rec = fs::read_to_string(
        t.path()
            .join(format!(".local/state/yo/sessions/id-{id}.json")),
    )
    .unwrap();
    assert!(rec.contains(r#""harness": "codex""#), "{rec}");
}

#[test]
fn a_codex_session_in_the_shared_daemon_is_listed_and_not_reached_or_retitled() {
    let (t, sys, api) = with_clone();
    let id = "01a21b23-09e9-7f73-a7b7-d687bad4ff87";
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    fake.running(&[(id, 40, &api)]);
    fake.daemon(40);
    fake.rollout(
        "2026/11/26",
        id,
        &api,
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    sys.set_env("CODEX_THREAD_ID", id);
    sys.set_env("ITERM_SESSION_ID", "w0t0p0:STARTER");
    let out = yo(&sys, &api, &["adopt"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("so yo can't reach or end it"),
        "{}",
        out.out
    );
    let rec = fs::read_to_string(
        t.path()
            .join(format!(".local/state/yo/sessions/id-{id}.json")),
    )
    .unwrap();
    assert!(!rec.contains(r#""tab""#), "{rec}");
    let out = yo(&sys, &api, &["title", "new"]);
    assert_eq!(out.code, 1);
    assert!(out.err.contains("which tab is its own"), "{}", out.err);
    // Nothing above asked iTerm about the starter's tab.
    assert!(
        !sys.calls().iter().any(|c| c.program == "osascript"),
        "{:?}",
        sys.calls()
    );

    // Its rollout has a turn started: working.
    let out = yo(&sys, &api, &["sessions"]);
    assert!(out.out.contains("\nworking (daemon)  api "), "{}", out.out);
    assert!(
        out.out.contains("(daemon) = in a background server"),
        "{}",
        out.out
    );
    let out = yo(&sys, &api, &[id, "hello"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("your message was not delivered") && !out.out.contains("kill"),
        "{}",
        out.out
    );
    // From inside it: no tab of the environment's is closed, and nothing
    // is ended.
    let out = yo(&sys, &api, &["down", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("  close no tab\n") && out.out.contains("yo leaves it running"),
        "{}",
        out.out
    );
    // From outside it, by name.
    sys.set_env("CODEX_THREAD_ID", "");
    let out = yo(&sys, &api, &["down", id, "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("yo leaves it running")
            && !out.out.contains("end its")
            && !out.out.contains("no session id recorded"),
        "{}",
        out.out
    );
    assert!(sys.signals().is_empty());
}

/// `with_session`'s worktree, as `down` asks git about it.
fn worktree_git(sys: &FakeSys, api: &Path, wt: &Path) {
    let (a, w) = (api.display().to_string(), wt.display().to_string());
    sys.answer_ok("git", &["-C", &w, "rev-parse", "--show-toplevel"], &w);
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--git-common-dir"],
        &format!("{a}/.git"),
    );
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--abbrev-ref", "HEAD"],
        "feat",
    );
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], "");
    sys.answer_ok("git", &["-C", &a, "worktree", "remove", &w], "");
}

/// A live claude session `id` as pid `pid`, on `tty`, saying `status`.
fn live_claude(t: &TempDir, sys: &FakeSys, pid: u32, id: &str, tty: &str, status: &str) {
    let sessions = t.path().join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join(format!("{pid}.json")),
        format!(r#"{{"pid": {pid}, "sessionId": "{id}", "cwd": "/w", "status": "{status}"}}"#),
    )
    .unwrap();
    sys.add_process(pid, "claude", Some(tty));
}

#[test]
fn down_name_tears_down_another_session_and_closes_its_tab() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    // The real runner, in another tab; iTerm shows feat's tab, titled.
    sys.set_env("YO_DRY_LAUNCH", "");
    sys.set_env("ITERM_SESSION_ID", "w0t2p0:ME");
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-"], "/dev/ttys009\tpty-W/40\tfeat\n");
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"tab": "pty-W/40", "#, 1)).unwrap();
    live_claude(
        &t,
        &sys,
        77,
        "abcdef12-0000-4000-8000-000000000000",
        "ttys009",
        "idle",
    );

    let before = snapshot(t.path());
    let out = yo(&sys, &api, &["down", "feat", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    for want in [
        "Tearing down feat would:\n",
        "  branch:   feat   (KEPT — not deleted)\n",
        "  forget it in yo's session ledger (src__api-worktrees__feat)\n",
        "  end its claude session (pid 77), idle\n",
        "  close its iTerm2 tab (pty-W/40)\n",
    ] {
        assert!(out.out.contains(want), "missing {want:?} in:\n{}", out.out);
    }
    assert!(sys.signals().is_empty());
    assert_eq!(snapshot(t.path()), before);
    let changing = |c: &yo_core::sys::CommandSpec| {
        c.args.iter().any(|x| x == "remove") || (c.program == "osascript" && c.args.len() > 1)
    };
    assert!(!sys.calls().iter().any(changing));

    let out = yo(&sys, &api, &["down", "feat", "--yes"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(out.out.ends_with("feat torn down.\n"), "{}", out.out);
    assert_eq!(sys.signals(), [(77, yo_core::sys::Signal::Hup)]);
    assert!(!rec.exists());
    assert!(
        sys.calls()
            .iter()
            .any(|c| c.program == "osascript" && c.args == ["-", "", "pty-W/40"]),
        "its tab, by the tab alone"
    );
}

#[test]
fn down_children_skips_the_working_and_sessions_lists_by_from() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    let ledger = t.path().join(".local/state/yo/sessions");
    let put = |key: &str, body: &str| fs::write(ledger.join(format!("{key}.json")), body).unwrap();
    let rec = ledger.join("src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"from": "home", "#, 1)).unwrap();
    let a = api.display();
    put(
        "id-home",
        &format!(r#"{{"worktree": "{a}", "sessionId": "home-1", "name": "home", "mode": "here"}}"#),
    );
    put(
        "id-busy",
        &format!(
            r#"{{"worktree": "{a}", "sessionId": "busy-1", "name": "busy", "mode": "here", "from": "home"}}"#
        ),
    );
    live_claude(&t, &sys, 50, "home-1", "ttys001", "busy");
    live_claude(&t, &sys, 60, "busy-1", "ttys002", "busy");

    let out = yo(&sys, &api, &["sessions", "--from", "home"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("feat") && out.out.contains("busy"),
        "{}",
        out.out
    );
    assert!(!out.out.contains("home-1"), "{}", out.out);

    // From outside any session there's no "this one".
    let out = yo(&sys, &api, &["down", "--children", "--dry-run"]);
    assert_ne!(out.code, 0);
    assert!(out.err.contains("not inside a session"), "{}", out.err);

    sys.set_env("CLAUDE_CODE_SESSION_ID", "home-1");
    let before = snapshot(t.path());
    let out = yo(&sys, &api, &["down", "--children", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("Tearing down feat would:\n"),
        "{}",
        out.out
    );
    assert!(
        out.out.contains("Skipped:\n  busy: may still be working\n"),
        "{}",
        out.out
    );
    assert_eq!(snapshot(t.path()), before);

    // Answered yes at the question, rather than with --yes.
    sys.push_answers(["y\n"]);
    let out = yo(&sys, &api, &["down", "--children"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(out.out.contains("Tear down feat? [y/N] "), "{}", out.out);
    assert!(out.out.ends_with("torn down: feat.\n"), "{}", out.out);
    assert!(!rec.exists());
    assert!(ledger.join("id-busy.json").exists());
    assert!(ledger.join("id-home.json").exists());
}

#[test]
fn down_name_asks_about_a_busy_session_and_says_what_it_cant_find() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    live_claude(
        &t,
        &sys,
        77,
        "abcdef12-0000-4000-8000-000000000000",
        "ttys009",
        "busy",
    );
    let before = snapshot(t.path());
    // No answer (the fake's stdin is at its end): a no.
    let out = yo(&sys, &api, &["down", "feat"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("  end its claude session (pid 77), STILL WORKING\n"),
        "{}",
        out.out
    );
    assert!(
        out.out
            .contains("feat may still be working. Tear it down anyway? [y/N] "),
        "{}",
        out.out
    );
    assert!(out.out.ends_with("aborted.\n"), "{}", out.out);
    assert_eq!(snapshot(t.path()), before);
    assert!(sys.signals().is_empty());

    let out = yo(&sys, &api, &["down", "nosuch"]);
    assert_ne!(out.code, 0);
    assert!(
        out.err
            .contains("no session matches 'nosuch' (yo sessions lists them)"),
        "{}",
        out.err
    );
    // Two records by one name.
    let ledger = t.path().join(".local/state/yo/sessions");
    fs::write(
        ledger.join("id-twin.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "twin-1", "name": "feat", "mode": "here"}}"#,
            api.display()
        ),
    )
    .unwrap();
    let out = yo(&sys, &api, &["down", "feat"]);
    assert_ne!(out.code, 0);
    assert!(
        out.err.contains("ambiguous: 2 sessions match 'feat'"),
        "{}",
        out.err
    );
}

#[test]
fn down_children_goes_on_past_one_that_fails() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    let ledger = t.path().join(".local/state/yo/sessions");
    let rec = ledger.join("src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"from": "home-1", "#, 1)).unwrap();
    // A second child, whose worktree removal git refuses.
    let two = api.with_file_name("api-worktrees").join("two");
    fs::create_dir_all(&two).unwrap();
    fs::write(
        ledger.join("src__api-worktrees__two.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "two-1", "name": "two", "repo": "api", "from": "home-1"}}"#,
            two.display()
        ),
    )
    .unwrap();
    worktree_git(&sys, &api, &two);
    let (a, w) = (api.display().to_string(), two.display().to_string());
    sys.answer(
        "git",
        &["-C", &a, "worktree", "remove", &w],
        yo_core::fake::failed(1),
    );
    sys.set_env("CLAUDE_CODE_SESSION_ID", "home-1");

    let out = yo(&sys, &api, &["down", "--children", "--yes"]);
    assert_eq!(out.code, 1, "{}\n{}", out.out, out.err);
    assert!(out.out.contains("torn down: feat.\n"), "{}", out.out);
    assert!(out.out.ends_with("not torn down: two.\n"), "{}", out.out);
    assert!(!rec.exists());
    assert!(ledger.join("src__api-worktrees__two.json").exists());

    // sessions --from lists it by the id it was started from (by name too:
    // the core test started_from_matches_a_session_however_it_is_named).
    let out = yo(&sys, &api, &["sessions", "--from", "home-1"]);
    assert!(out.out.contains("two"), "{}", out.out);
}

#[test]
fn down_name_says_a_codex_session_with_no_id_may_be_running() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    fs::write(
        &rec,
        format!(
            r#"{{"worktree": "{}", "name": "feat", "repo": "api", "harness": "codex"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    let out = yo(&sys, &api, &["down", "feat", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "  (it may still be running: no session id recorded yet, so yo can't tell)\n"
        ),
        "{}",
        out.out
    );
    let out = yo(&sys, &api, &["down", "feat", "--yes"]);
    assert_ne!(out.code, 0);
    assert!(
        out.err.contains(
            "can't tell whether feat is still working, and can't quit it: no session id is recorded for it yet"
        ),
        "{}",
        out.err
    );
    assert!(rec.exists());
}

/// `feat` as a live Codex session (pid 40 on `/dev/ttys020`), recorded in
/// tab `pty-W/40`, from `from` if given.
fn live_codex(t: &TempDir, sys: &FakeSys, wt: &Path, from: Option<&str>) {
    let id = "01a222b8-402c-7bf3-9011-65c9a371cf98";
    let from = from
        .map(|f| format!(r#""from": "{f}", "#))
        .unwrap_or_default();
    fs::write(
        t.path()
            .join(".local/state/yo/sessions/src__api-worktrees__feat.json"),
        format!(
            r#"{{{from}"worktree": "{}", "sessionId": "{id}", "name": "feat", "repo": "api", "title": "feat", "harness": "codex", "tab": "pty-W/40"}}"#,
            wt.display()
        ),
    )
    .unwrap();
    yo_core::fake::FakeCodex { sys }.running(&[(id, 40, wt)]);
}

#[test]
fn down_name_quits_a_codex_session_through_its_tab() {
    use yo_core::harness::Harness;
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    live_codex(&t, &sys, &wt, None);
    // The real runner, in another tab; iTerm shows feat's tab.
    sys.set_env("YO_DRY_LAUNCH", "");
    sys.set_env("ITERM_SESSION_ID", "w0t2p0:ME");
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-"], "/dev/ttys020\tpty-W/40\tfeat\n");
    let typed = || {
        sys.calls()
            .iter()
            .any(|c| c.program == "osascript" && c.args.iter().any(|a| a == "/quit"))
    };

    let out = yo(&sys, &api, &["down", "feat", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains("  quit its codex session (pid 40) with /quit, typed into its tab (yo can't tell whether it's still working)\n"),
        "{}",
        out.out
    );
    assert!(!out.out.contains("end its"), "{}", out.out);
    assert!(!typed());

    // Its rollout says what it's doing: still quit by typing, saying so.
    let rollout = yo_core::fake::FakeCodex { sys: &sys }.rollout(
        "2026/11/28",
        "01a222b8-402c-7bf3-9011-65c9a371cf98",
        &wt,
        "2026-11-28T15:13:50.000Z",
        "cli",
        "Plucky Gary",
    );
    let out = yo(&sys, &api, &["down", "feat", "--dry-run"]);
    assert!(
        out.out.contains(
            "  quit its codex session (pid 40) with /quit, typed into its tab (STILL WORKING)\n"
        ),
        "{}",
        out.out
    );
    let mut text = fs::read_to_string(&rollout).unwrap();
    text.push_str(
        r#"{"timestamp":"2026-11-28T15:14:00Z","type":"event_msg","payload":{"type":"task_complete"}}"#,
    );
    text.push('\n');
    fs::write(&rollout, text).unwrap();
    let out = yo(&sys, &api, &["down", "feat", "--dry-run"]);
    assert!(
        out.out
            .contains("  quit its codex session (pid 40) with /quit, typed into its tab (idle)\n"),
        "{}",
        out.out
    );
    fs::remove_file(&rollout).unwrap();

    // Typed, but this fake Codex never exits: refused, nothing torn down.
    let keys = yo_core::harness::codex::Codex.quit_keys().unwrap();
    sys.answer_ok(
        "osascript",
        &["-", "/dev/ttys020", &keys.clear, "/quit"],
        "typed\n",
    );
    let out = yo(&sys, &api, &["down", "feat", "--yes"]);
    assert_ne!(out.code, 0);
    assert!(typed());
    assert!(
        out.out
            .contains("==> quitting its codex session (pid 40) with /quit\n"),
        "{}",
        out.out
    );
    assert!(
        out.err.contains("still running 10s after /quit"),
        "{}",
        out.err
    );
    assert!(
        t.path()
            .join(".local/state/yo/sessions/src__api-worktrees__feat.json")
            .exists()
    );
}

#[test]
fn down_children_says_why_it_cant_quit_a_codex_child() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    live_codex(&t, &sys, &wt, Some("home-1"));
    live_claude(&t, &sys, 50, "home-1", "ttys001", "busy");
    sys.set_env("CLAUDE_CODE_SESSION_ID", "home-1");
    // A dry launch can't see iTerm's tabs.
    let out = yo(&sys, &api, &["down", "--children", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "Skipped:\n  feat: may still be working, and yo can't quit it: yo can't see iTerm2's tabs\n"
        ),
        "{}",
        out.out
    );
}

#[test]
fn down_children_says_why_it_skips_each() {
    let (t, sys, api, wt) = with_session();
    worktree_git(&sys, &api, &wt);
    let w = wt.display().to_string();
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], " M a.rs\n");
    let ledger = t.path().join(".local/state/yo/sessions");
    let rec = ledger.join("src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"from": "home-1", "#, 1)).unwrap();
    fs::write(
        ledger.join("id-cindy.json"),
        format!(
            r#"{{"worktree": "{}", "sessionId": "cindy-1", "name": "cindy-home", "home": true, "agent": "cindy", "mode": "here", "from": "home-1"}}"#,
            api.display()
        ),
    )
    .unwrap();
    sys.set_env("CLAUDE_CODE_SESSION_ID", "home-1");
    let out = yo(&sys, &api, &["down", "--children", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("  feat: uncommitted changes (--discard to lose them):\n         M a.rs\n"),
        "{}",
        out.out
    );
    assert!(
        out.out.contains(
            "  cindy-home: cindy-home is cindy's home, which yo keeps; quit its session with /exit instead\n"
        ),
        "{}",
        out.out
    );
    assert!(out.out.ends_with("nothing to tear down.\n"), "{}", out.out);
}

/// The question before opening Codex says what to do there and how to get
/// back, since Codex's screen covers anything printed after it.
#[test]
fn setup_approve_question() {
    let a = yo_core::setup::Approve {
        harness: "codex".into(),
        command: "codex".into(),
        how: "choose Trust all, then /quit to come back to setup",
    };
    assert_eq!(
        crate::setup::approve_question(&a),
        "Open codex now to approve yo's hooks? choose Trust all, then /quit to come back to setup."
    );
}

/// The hidden commands a runner starts name it; one yo doesn't know is
/// refused, rather than reached through another.
#[test]
fn a_hidden_command_refuses_a_runner_it_does_not_know() {
    let (_t, sys, api, _wt) = with_session();
    for args in [
        &["_end-session", "--runner=nope", "s1", "30"][..],
        &[
            "_type-in-pane",
            "--runner=nope",
            "--",
            "1",
            "/dev/ttys001",
            "A",
            "t",
            "yo:yo",
            "ls",
        ],
    ] {
        let out = yo(&sys, &api, args);
        assert_eq!(out.err, "yo: no runner 'nope'\n", "{args:?}");
        assert_ne!(out.code, 0);
        assert!(sys.signals().is_empty() && sys.calls().iter().all(|c| c.program != "osascript"));
    }
}

/// `live_states`, with `busy` a background session (job `abcd1234`, named
/// `busy` to Claude) and `old` a stopped one.
fn background_states() -> (TempDir, Arc<FakeSys>, std::path::PathBuf) {
    let (t, sys, home) = live_states();
    let ledger = home.join(".local/state/yo/sessions");
    for (name, job) in [("busy", "abcd1234"), ("old", "0ld0ld00")] {
        let rec = ledger.join(format!("src__api-worktrees__{name}.json"));
        let text = fs::read_to_string(&rec).unwrap();
        fs::write(
            &rec,
            text.replacen('{', &format!(r#"{{"background": "{job}", "#), 1),
        )
        .unwrap();
    }
    let wt = home.join("src/api-worktrees/busy");
    fs::write(
        home.join(".claude/sessions/41.json"),
        format!(
            r#"{{"pid": 41, "sessionId": "s-busy", "cwd": "{}", "kind": "bg", "jobId": "abcd1234", "name": "busy", "status": "busy", "statusUpdatedAt": 9990000}}"#,
            wt.display()
        ),
    )
    .unwrap();
    (t, sys, home)
}

#[test]
fn sessions_list_a_background_one() {
    let (_t, sys, home) = background_states();
    let out = yo(&sys, &home, &["sessions"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("\nworking (background)   busy  api   claude   10s    T busy\n"),
        "{}",
        out.out
    );
    assert!(
        out.out.contains(
            "\n(background) = run by its harness with no tab of its own (yo --bg): yo <name> takes it over in a tab\n"
        ),
        "{}",
        out.out
    );
    // Its runner is bg, whichever runner it's taken over in; a stopped
    // one's too.
    let out = yo(&sys, &home, &["sessions", "--columns=name,runner"]);
    assert!(out.out.contains("\nbusy  bg\n"), "{}", out.out);
    assert!(out.out.contains("\nold   bg\n"), "{}", out.out);
    assert!(out.out.contains("\ndone  iterm\n"), "{}", out.out);
}

#[test]
fn background_dry_runs_say_what_they_would_do() {
    let (_t, sys, home) = background_states();
    let job = |j: &str| {
        format!(
            "env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT -u CLAUDE_CODE_SESSION_ID -u CLAUDE_CODE_MESSAGING_SOCKET -u CLAUDE_JOB_DIR -u YO_SESSION_KEY -u ITERM_SESSION_ID -u TMUX -u TMUX_PANE claude {j}"
        )
    };
    // Taken over, with the message typed.
    let out = yo(&sys, &home, &["busy", "--dry-run", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(&format!(
            "  - open [T busy] taking it over, then type: hi\n      {}\n",
            job("attach abcd1234")
        )),
        "{}",
        out.out
    );
    // Without bringing anything forward: typed into a takeover, else relayed.
    let out = yo(&sys, &home, &["busy", "--no-focus", "--dry-run", "hi"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "  - type into the tab taking it over, if one still is, without bringing it forward: hi\n      (if none is: relay it to busy)\n"
        ),
        "{}",
        out.out
    );
    // A stopped one is taken over, which starts it again.
    let out = yo(&sys, &home, &["old", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.starts_with(&format!(
            "==> old is stopped: taking it over starts it again\ndry run: would\n  - open [T old] taking it over\n      {}\n",
            job("attach 0ld0ld00")
        )),
        "{}",
        out.out
    );
    // Resumed in the background, as it was (only said, with dry runners).
    sys.set_env("YO_DRY_LAUNCH", "1");
    let out = yo(&sys, &home, &["resume", "old"]);
    assert_eq!(out.code, 0, "{}", out.err);
    let old = home.join("src/api-worktrees/old");
    assert!(
        out.out.contains(&format!(
            "==> dry start in the background: [old] in {}\n        {}\n",
            old.display(),
            job("--bg --resume s-old")
        )),
        "{}",
        out.out
    );
    assert!(!sys.calls().iter().any(|c| c.program == "sh"));
}

#[test]
fn a_background_start_dry_run() {
    let (t, sys, api) = with_clone();
    let before = snapshot(t.path());
    // --bg, taken over in tmux later.
    let out = yo(
        &sys,
        &api,
        &["--bg", "--runner=tmux", "--dry-run", "feat", "do it"],
    );
    assert_eq!(out.code, 0, "{}", out.err);
    let wt = api.with_file_name("api-worktrees").join("feat");
    assert!(
        out.out.contains(&format!(
            "  - start [feat] in the background in {}\n      env -u CLAUDECODE ",
            wt.display()
        )),
        "{}",
        out.out
    );
    assert!(
        out.out.contains(" claude --permission-mode auto --bg "),
        "{}",
        out.out
    );
    assert!(!out.out.contains("--session-id"), "{}", out.out);
    assert!(!sys.calls().iter().any(|c| c.program == "sh"));
    assert_eq!(snapshot(t.path()), before);
}

/// `with_session`'s session as a Codex background one: a thread on yo's
/// app-server (pid 70).
fn with_codex_background() -> (TempDir, Arc<FakeSys>, std::path::PathBuf) {
    let (t, sys, api, wt) = with_session();
    let (a, w) = (api.display().to_string(), wt.display().to_string());
    sys.answer_ok("git", &["-C", &w, "rev-parse", "--show-toplevel"], &w);
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--git-common-dir"],
        &format!("{a}/.git"),
    );
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], "");
    let id = "abcdef12-0000-4000-8000-000000000000";
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(
        &rec,
        text.replacen(
            '{',
            &format!(r#"{{"harness": "codex", "background": "{id}", "#),
            1,
        ),
    )
    .unwrap();
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    fake.running(&[(id, 70, &wt)]);
    fake.yo_server(70);
    (t, sys, wt)
}

#[test]
fn down_says_it_interrupts_a_codex_background_sessions_turn() {
    let (_t, sys, wt) = with_codex_background();
    let out = yo(&sys, &wt, &["down", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("\n  stop its codex background session (its turn interrupted).\n"),
        "{}",
        out.out
    );
    assert!(sys.signals().is_empty());
}

#[test]
fn a_message_to_a_codex_background_session_is_sent_not_typed() {
    let (_t, sys, wt) = with_codex_background();
    let out = yo(&sys, &wt, &["feat", "--dry-run", "hi there"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("send to its codex background session, in your voice: hi there"),
        "{}",
        out.out
    );
    // With dry runners, it says what it would send.
    let out = yo(&sys, &wt, &["feat", "hi there"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "dry send to feat (codex abcdef12-0000-4000-8000-000000000000), in your voice: hi there"
        ),
        "{}",
        out.out
    );
}

/// feat as a Claude background session (job abcdef12, pid 77), its
/// worktree clean.
fn with_background_session() -> (
    TempDir,
    Arc<FakeSys>,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let (t, sys, api, wt) = with_session();
    let (a, w) = (api.display().to_string(), wt.display().to_string());
    sys.answer_ok("git", &["-C", &w, "rev-parse", "--show-toplevel"], &w);
    sys.answer_ok(
        "git",
        &["-C", &w, "rev-parse", "--git-common-dir"],
        &format!("{a}/.git"),
    );
    sys.answer_ok("git", &["-C", &w, "status", "--porcelain"], "");
    let id = "abcdef12-0000-4000-8000-000000000000";
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(
        &rec,
        text.replacen('{', r#"{"background": "abcdef12", "#, 1),
    )
    .unwrap();
    let sessions = t.path().join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("77.json"),
        format!(
            r#"{{"pid": 77, "sessionId": "{id}", "cwd": "{w}", "kind": "bg", "jobId": "abcdef12", "status": "idle"}}"#
        ),
    )
    .unwrap();
    sys.add_process(77, "claude", Some("ttys050"));
    (t, sys, api, wt)
}

#[test]
fn down_says_it_stops_a_background_session() {
    let (_t, sys, _api, wt) = with_background_session();
    let out = yo(&sys, &wt, &["down", "--dry-run"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out
            .contains("\n  stop its claude background session (claude stop).\n"),
        "{}",
        out.out
    );
    assert!(sys.signals().is_empty());
}

#[test]
fn down_inside_a_background_session_stops_it_once_yo_is_done() {
    let (t, sys, api, wt) = with_background_session();
    // yo runs as one of its commands; iTerm shows the tab taking it over.
    sys.set_env("CLAUDE_JOB_DIR", "/h/.claude/jobs/abcdef12");
    sys.set_env(
        "CLAUDE_CODE_SESSION_ID",
        "abcdef12-0000-4000-8000-000000000000",
    );
    sys.set_env("YO_DRY_LAUNCH", "");
    sys.answer_ok("pgrep", &["-axq", "iTerm2"], "");
    sys.answer_ok("osascript", &["-"], "/dev/ttys009\tpty-W/40\tfeat\n");
    sys.add_process(42, "claude", Some("ttys009"));
    sys.set_command(42, "claude attach abcdef12");
    sys.set_foreground("ttys009", 42);
    let rec = t
        .path()
        .join(".local/state/yo/sessions/src__api-worktrees__feat.json");
    let text = fs::read_to_string(&rec).unwrap();
    fs::write(&rec, text.replacen('{', r#"{"tab": "pty-W/40", "#, 1)).unwrap();
    let before = snapshot(t.path());
    // No answer (the fake's stdin is at its end): a no.
    let out = yo(&sys, &wt, &["down"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "\n  stop its claude background session (claude stop), once yo is done, \
             and close the tab taking it over (pty-W/40).\n"
        ),
        "{}",
        out.out
    );
    assert!(
        out.out
            .contains("Remove the worktree and stop its background session? [y/N] "),
        "{}",
        out.out
    );
    assert!(out.out.ends_with("aborted.\n"), "{}", out.out);
    assert_eq!(snapshot(t.path()), before);

    // From outside a yo worktree: its record is found by its id, and only
    // the session goes.
    let out = yo(&sys, &api, &["down"]);
    assert_eq!(out.code, 0, "{}", out.err);
    assert!(
        out.out.contains(
            "\n  stop its claude background session (claude stop), once yo is done, \
             and close the tab taking it over (pty-W/40).\n"
        ),
        "{}",
        out.out
    );
    assert!(
        out.out
            .contains("\nStop its background session? [y/N] aborted.\n"),
        "{}",
        out.out
    );
    assert_eq!(snapshot(t.path()), before);
    assert!(sys.signals().is_empty());
}

/// `yo _api` given `calls`, a line each: its exit status, its output and
/// its errors.
fn api(sys: &Arc<FakeSys>, cwd: &Path, calls: &str) -> Out {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run::api(sys.clone(), cwd, calls.as_bytes(), &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

#[test]
fn the_api_answers_each_call_on_its_own_line_until_its_input_ends() {
    let (t, sys) = sandbox(Some(
        r#"{"repos": {"api": {"path": "/src/api"}, "web": {"path": "/src/web"}}}"#,
    ));
    let got = api(
        &sys,
        t.path(),
        "{\"call\":\"startOptions\"}\n{\"call\":\"approve\"}\n{\"call\":\"sessions\",\"filter\":{\"needsMe\":true}}\n",
    );
    assert_eq!((got.code, got.err.as_str()), (0, ""));
    let replies: Vec<serde_json::Value> = got
        .out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 3, "{}", got.out);
    assert_eq!(
        replies[0]["startOptions"]["repos"],
        serde_json::json!(["api", "web"])
    );
    let refused = replies[1]["error"].as_str().unwrap();
    assert!(refused.starts_with("not a call this yo knows"), "{refused}");
    assert_eq!(replies[2]["listing"]["rows"], serde_json::json!([]));
}

#[test]
fn the_api_with_a_config_it_cant_load_says_so_on_stderr_only() {
    let (t, sys) = sandbox(Some("{not json"));
    let got = api(&sys, t.path(), "{\"call\":\"startOptions\"}\n");
    assert_eq!((got.code, got.out.as_str()), (1, ""));
    assert!(got.err.starts_with("yo _api: "), "{}", got.err);
}

/// A sandbox whose `yo` is `~/bin/yo`, with (`built`) `yo.app` beside it.
fn app_sandbox(built: bool) -> (TempDir, Arc<FakeSys>) {
    let (t, sys) = sandbox(None);
    let bin = t.path().join("bin");
    if built {
        fs::create_dir_all(bin.join("yo.app/Contents/MacOS")).unwrap();
        fs::write(bin.join("yo.app/Contents/MacOS/yo-app"), "").unwrap();
    }
    sys.set_yo_exe(&bin.join("yo"));
    (t, sys)
}

#[test]
fn app_with_no_bundle_beside_yo_says_how_to_build_one_and_opens_nothing() {
    let (t, sys) = app_sandbox(false);
    let got = yo(&sys, t.path(), &["app"]);
    assert_eq!((got.code, got.out.as_str()), (1, ""));
    assert_eq!(
        got.err,
        format!(
            "yo: no app at {}/bin/yo.app: Homebrew's yo installs one (`brew upgrade yo`), and `cargo xtask app` in a checkout of yo builds one beside its target/debug/yo\n",
            t.path().display()
        )
    );
    assert!(sys.calls().is_empty());
}

#[test]
fn app_opens_the_bundle_beside_yo_and_says_where_or_why_open_failed() {
    let (t, sys) = app_sandbox(true);
    let bundle = t.path().join("bin/yo.app");
    // Unanswered, the fake's `open` fails.
    let got = yo(&sys, t.path(), &["app"]);
    assert_eq!((got.code, got.out.as_str()), (1, ""));
    assert!(
        got.err
            .starts_with(&format!("yo: open couldn't open {}: ", bundle.display())),
        "{}",
        got.err
    );
    let open = sys.calls().last().unwrap().clone();
    assert_eq!(open.program, "open");
    assert_eq!(open.args.last(), Some(&bundle.display().to_string()));
    let args: Vec<&str> = open.args.iter().map(String::as_str).collect();
    sys.answer_ok("open", &args, "");
    let got = yo(&sys, t.path(), &["app"]);
    assert_eq!(
        (got.code, got.out, got.err.as_str()),
        (0, format!("==> opened {}\n", bundle.display()), "")
    );
    assert_eq!(sys.calls().last(), Some(&open));
}
