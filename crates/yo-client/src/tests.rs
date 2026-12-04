use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use yo_proto::{History, Message, MessageFilter, Said, Session, State, Verdict, Worktree};

use super::*;

/// An API that says what it was asked, and refuses to resume anything.
#[derive(Clone, Default)]
struct Echo(Arc<Mutex<Vec<String>>>);

impl Echo {
    fn asked(&self, what: String) {
        self.0.lock().unwrap().push(what);
    }
    fn done(&self, what: String) -> Result<Done, Error> {
        self.asked(what.clone());
        Ok(Done { notes: vec![what] })
    }
}

impl Api for Echo {
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error> {
        self.asked(format!("sessions {filter:?}"));
        let row = Session {
            key: "a".into(),
            state: State::NeedsYou,
            state_words: "needs you: permission".into(),
            since: Some(9),
            name: Some("a".into()),
            title: None,
            brief: Some("line one\nline \"two\"".into()),
            repo: filter.repo.clone(),
            profile: None,
            harness: "claude".into(),
            runner: "iterm".into(),
            branch: None,
            pr: None,
            last_prompt: None,
            last_tool: None,
            last_tool_summary: None,
            last_activity: None,
            cost_usd: Some(0.25),
            context_pct: Some(12.5),
            worktree: "/w/a".into(),
            started_by: None,
        };
        Ok(Listing {
            rows: vec![row],
            records: 3,
            now: 10,
            ..Listing::default()
        })
    }
    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        self.done(format!("focus {key}"))
    }
    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error> {
        self.done(format!("send {key} {text}"))
    }
    fn resume(&mut self, key: &str) -> Result<Done, Error> {
        self.asked(format!("resume {key}"));
        Err(Error(format!("{key} is running")))
    }
    fn down_preview(&mut self, down: &Down) -> Result<Preview, Error> {
        self.asked(format!("down_preview {}", down.key));
        Ok(Preview {
            lines: vec!["would remove it".into()],
            go: true,
            keys: vec![down.key.clone()],
        })
    }
    fn down(&mut self, down: &Down) -> Result<Done, Error> {
        self.done(format!("down {} {:?}", down.key, down.only))
    }
    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        self.asked("sweep_preview".into());
        Ok(Sweep {
            rows: vec![Worktree {
                repo: "api".into(),
                path: "/w/a".into(),
                branch: None,
                verdict: Verdict::Dead,
                why: "merged".into(),
            }],
            notes: vec![],
        })
    }
    fn sweep(&mut self, paths: &[String]) -> Result<Done, Error> {
        self.done(format!("sweep {paths:?}"))
    }
    fn start_options(&mut self) -> Result<StartOptions, Error> {
        self.asked("start_options".into());
        Ok(StartOptions {
            repos: vec!["api".into()],
            ..StartOptions::default()
        })
    }
    fn start(&mut self, start: &Start) -> Result<Done, Error> {
        self.done(format!("start {:?}", start.brief))
    }
    fn messages(&mut self, select: &MessageFilter) -> Result<Vec<Message>, Error> {
        self.asked(format!("messages {select:?}"));
        Ok(vec![Message {
            ts: 9000,
            from: None,
            to: "a".into(),
            via: "typed".into(),
            state: "sent".into(),
            text: "line one\nline \"two\"".into(),
        }])
    }
    fn history(&mut self, key: &str) -> Result<History, Error> {
        self.asked(format!("history {key}"));
        Ok(History {
            said: vec![Said {
                ts: 9000,
                what: "brief".into(),
                text: "line one\nline \"two\"".into(),
                message: None,
            }],
            prompts: true,
        })
    }
}

/// A [`Client`] over a pipe to `api`, [`serve`]d on a thread.
fn piped(mut api: impl Api + 'static) -> (Client, JoinHandle<io::Result<()>>) {
    let (calls_r, calls_w) = io::pipe().unwrap();
    let (replies_r, replies_w) = io::pipe().unwrap();
    let server = std::thread::spawn(move || serve(&mut api, BufReader::new(calls_r), replies_w));
    (Client::over(BufReader::new(replies_r), calls_w), server)
}

#[test]
fn every_call_reaches_the_api_and_its_answer_comes_back() {
    let echo = Echo::default();
    let (mut c, server) = piped(echo.clone());
    let filter = Filter {
        needs_me: true,
        repo: Some("api".into()),
        harness: None,
        from: None,
    };
    let listing = c.sessions(&filter).unwrap();
    assert_eq!(
        listing.rows[0].brief.as_deref(),
        Some("line one\nline \"two\"")
    );
    assert_eq!(listing.rows[0].repo.as_deref(), Some("api"));
    assert_eq!(listing.records, 3);
    assert_eq!(c.focus("a").unwrap().notes, ["focus a"]);
    assert_eq!(c.send("a", "go\non").unwrap().notes, ["send a go\non"]);
    assert_eq!(c.resume("a"), Err(Error("a is running".into())));
    let down = Down {
        key: "a".into(),
        children: true,
        only: Some(vec!["b".into()]),
    };
    assert_eq!(c.down_preview(&down).unwrap().keys, ["a"]);
    assert_eq!(c.down(&down).unwrap().notes, [r#"down a Some(["b"])"#]);
    assert_eq!(c.sweep_preview().unwrap().rows[0].verdict, Verdict::Dead);
    let paths = ["/w/a".to_string()];
    assert_eq!(c.sweep(&paths).unwrap().notes, [r#"sweep ["/w/a"]"#]);
    assert_eq!(c.start_options().unwrap().repos, ["api"]);
    let start = Start {
        brief: "it's \"quoted\" $(not run)".into(),
        ..Start::default()
    };
    assert_eq!(
        c.start(&start).unwrap().notes,
        [r#"start "it's \"quoted\" $(not run)""#]
    );
    let select = MessageFilter {
        session: Some("a".into()),
        from: None,
    };
    let messages = c.messages(&select).unwrap();
    assert_eq!(messages[0].text, "line one\nline \"two\"");
    assert_eq!(messages[0].from, None);
    let history = c.history("a").unwrap();
    assert!(history.prompts);
    assert_eq!(history.said[0].what, "brief");
    assert_eq!(history.said[0].text, "line one\nline \"two\"");
    drop(c);
    // The end of its input ends the server.
    server.join().unwrap().unwrap();
    assert_eq!(echo.0.lock().unwrap().len(), 12);
}

#[test]
fn a_line_that_isnt_a_call_is_refused_and_the_next_is_answered() {
    let (calls_r, mut calls_w) = io::pipe().unwrap();
    let (replies_r, replies_w) = io::pipe().unwrap();
    let server =
        std::thread::spawn(move || serve(&mut Echo::default(), BufReader::new(calls_r), replies_w));
    calls_w
        .write_all(b"{\"call\":\"approve\",\"key\":\"a\"}\n\n{\"call\":\"focus\",\"key\":\"a\"}\n")
        .unwrap();
    drop(calls_w);
    let mut replies = BufReader::new(replies_r).lines();
    let first: Reply = serde_json::from_str(&replies.next().unwrap().unwrap()).unwrap();
    assert!(
        matches!(&first, Reply::Error(Error(e)) if e.starts_with("not a call this yo knows")),
        "{first:?}"
    );
    let second: Reply = serde_json::from_str(&replies.next().unwrap().unwrap()).unwrap();
    assert_eq!(
        second,
        Reply::Done(Done {
            notes: vec!["focus a".into()]
        })
    );
    assert!(replies.next().is_none());
    server.join().unwrap().unwrap();
}

#[test]
fn a_pipe_that_ends_is_an_error_not_a_hang() {
    let (_calls_r, calls_w) = io::pipe().unwrap();
    let (replies_r, replies_w) = io::pipe().unwrap();
    drop(replies_w);
    let mut c = Client::over(BufReader::new(replies_r), calls_w);
    let e = c.focus("a").unwrap_err();
    assert!(e.0.starts_with("lost yo _api"), "{e}");
    // Given a pipe, it has nothing to start again.
    assert_eq!(c.focus("a"), Err(Error("yo _api has gone".into())));
}

#[test]
fn a_reply_of_the_wrong_kind_is_an_error() {
    let (calls_r, calls_w) = io::pipe().unwrap();
    let (replies_r, mut replies_w) = io::pipe().unwrap();
    replies_w.write_all(b"{\"done\":{\"notes\":[]}}\n").unwrap();
    let mut c = Client::over(BufReader::new(replies_r), calls_w);
    let e = c.sessions(&Filter::default()).unwrap_err();
    assert!(e.0.starts_with("yo _api answered Listing with Done"), "{e}");
    drop(calls_r);
}

/// A directory of its own under the system's temporary one, removed when
/// dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("yo-client-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn a_yo_that_exits_is_started_again_on_the_next_call_and_the_lost_call_isnt_sent_again() {
    use std::os::unix::fs::PermissionsExt;

    let dir = Scratch::new("restart");
    let starts = dir.0.join("starts");
    // A `yo` that answers one call, then exits, and counts its starts.
    let yo = dir.0.join("yo");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = _api ] || exit 2\necho start >> '{}'\nread -r call\necho '{{\"done\":{{\"notes\":[\"one\"]}}}}'\n",
        starts.display()
    );
    std::fs::write(&yo, script).unwrap();
    std::fs::set_permissions(&yo, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut c = Client::spawn(yo);
    assert_eq!(c.focus("a").unwrap().notes, ["one"]);
    let lost = c.focus("a").unwrap_err();
    assert!(lost.0.starts_with("lost yo _api"), "{lost}");
    assert_eq!(c.focus("a").unwrap().notes, ["one"]);
    drop(c);
    let count = std::fs::read_to_string(&starts).unwrap().lines().count();
    assert_eq!(count, 2);
}

#[test]
fn a_yo_that_cant_start_says_so() {
    let dir = Scratch::new("missing");
    let mut c = Client::spawn(dir.0.join("no-yo-here"));
    let e = c.focus("a").unwrap_err();
    assert!(e.0.starts_with("can't start "), "{e}");
}
