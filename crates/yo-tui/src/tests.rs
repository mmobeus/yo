use std::sync::{Arc, Mutex};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use yo_proto::{
    Done, Down, Error, History, Listing, Message, MessageFilter, Pr, Preview, Session, Start,
    StartOptions, State, Sweep, Verdict, Worktree,
};

use super::*;

pub fn session(key: &str) -> Session {
    Session {
        key: key.into(),
        state: State::Ready,
        state_words: "ready".into(),
        since: None,
        name: Some(key.into()),
        title: None,
        brief: None,
        repo: Some("api".into()),
        profile: None,
        harness: "claude".into(),
        runner: "iterm".into(),
        branch: None,
        pr: None,
        last_prompt: None,
        last_tool: None,
        last_tool_summary: None,
        last_activity: None,
        cost_usd: None,
        context_pct: None,
        worktree: format!("/w/{key}"),
        started_by: None,
    }
}

pub fn listing(rows: Vec<Session>) -> Listing {
    Listing {
        records: rows.len().max(1),
        rows,
        now: 1000,
        ..Listing::default()
    }
}

/// The screen, a line per row, trailing blanks cut.
fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
    t.draw(|f| view::draw(f, app)).unwrap();
    let buf = t.backend().buffer();
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn draws_the_rows_the_selected_ones_detail_and_the_keys() {
    let mut app = App::default();
    let mut a = session("a");
    a.state = State::NeedsYou;
    a.state_words = "needs you: permission".into();
    a.since = Some(940);
    a.title = Some("fix the tests".into());
    a.brief = Some("make\nthem pass".into());
    a.branch = Some("issue_7".into());
    a.pr = Some(Pr {
        number: 12,
        state: "open".into(),
    });
    a.last_prompt = Some("go on".into());
    a.last_activity = Some(990);
    a.last_tool = Some("Bash".into());
    a.last_tool_summary = Some("cargo test".into());
    a.cost_usd = Some(1.5);
    a.context_pct = Some(42.0);
    let mut b = session("b");
    b.harness = "codex".into();
    let mut l = listing(vec![a, b]);
    l.records = 3;
    app.reply(app::Reply::Listing(Ok(l)));
    app.filter.repo = Some("api".into());
    let got = screen(&app, 100, 20);
    let want = [
        "yo tui  2 of 3 sessions  (repo api)",
        "STATE                  NAME  REPO  HARNESS  SINCE  COST   CONTEXT  TOOL              TITLE",
        "needs you: permission  a     api   claude   1m     $1.50  42%      Bash: cargo test  fix the tests",
        "ready                  b     api   codex    -      -      -        -                 -",
        "",
        "┌ a · claude · iterm ──────────────────────────────────────────────────────────────────────────────┐",
        "│title       fix the tests                                                                         │",
        "│last prompt go on (10s ago)                                                                       │",
        "│last tool   Bash: cargo test                                                                      │",
        "│branch      issue_7  PR #12 (open)                                                                │",
        "│usage       $1.50 spent, context 42% full                                                         │",
        "│worktree    /w/a                                                                                  │",
        "│started by  -                                                                                     │",
        "│brief       make them pass                                                                        │",
        "│                                                                                                  │",
        "└──────────────────────────────────────────────────────────────────────────────────────────────────┘",
        "",
        "",
        view::KEYS[0],
        view::KEYS[1],
    ];
    assert_eq!(got, want);
}

#[test]
fn says_when_theres_nothing_to_show() {
    let mut app = App::default();
    assert_eq!(screen(&app, 60, 16)[1], "looking…");
    app.reply(app::Reply::Listing(Err(Error("no ledger".into()))));
    assert_eq!(screen(&app, 60, 16)[1], "no ledger");
    let mut none = listing(vec![]);
    none.records = 0;
    app.reply(app::Reply::Listing(Ok(none)));
    assert_eq!(screen(&app, 60, 16)[1], "no sessions in the ledger");
    app.reply(app::Reply::Listing(Ok(listing(vec![]))));
    assert_eq!(screen(&app, 60, 16)[1], "no sessions match");
    app.filter.needs_me = true;
    assert_eq!(screen(&app, 60, 16)[1], "no sessions need you");
}

/// An API that records what it's asked, and lists one session.
struct Fake(Arc<Mutex<Vec<String>>>);

impl Api for Fake {
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error> {
        self.0
            .lock()
            .unwrap()
            .push(format!("look needs_me={}", filter.needs_me));
        Ok(listing(vec![session("a")]))
    }
    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        self.said(format!("focus {key}"))
    }
    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error> {
        self.said(format!("send {key} {text}"))
    }
    fn resume(&mut self, key: &str) -> Result<Done, Error> {
        self.said(format!("resume {key}"))
    }
    fn down_preview(&mut self, d: &Down) -> Result<Preview, Error> {
        self.said(format!("down_preview {} {}", d.key, d.children))?;
        Ok(Preview::default())
    }
    fn down(&mut self, d: &Down) -> Result<Done, Error> {
        self.said(format!("down {} {}", d.key, d.children))
    }
    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        self.said("sweep_preview".into())?;
        Ok(Sweep::default())
    }
    fn sweep(&mut self, paths: &[String]) -> Result<Done, Error> {
        self.said(format!("sweep {}", paths.join(",")))
    }
    fn start_options(&mut self) -> Result<StartOptions, Error> {
        self.said("start_options".into())?;
        Ok(StartOptions::default())
    }
    fn start(&mut self, s: &Start) -> Result<Done, Error> {
        self.said(format!("start {:?} {:?}", s.input, s.brief))
    }
    fn messages(&mut self, _: &MessageFilter) -> Result<Vec<Message>, Error> {
        Ok(Vec::new())
    }
    fn history(&mut self, _: &str) -> Result<History, Error> {
        Ok(History::default())
    }
}

impl Fake {
    fn said(&self, what: String) -> Result<Done, Error> {
        self.0.lock().unwrap().push(what);
        Ok(Done::default())
    }
}

#[test]
fn the_api_thread_looks_after_each_request_and_on_its_own_until_hung_up() {
    let asked_for = Arc::new(Mutex::new(Vec::new()));
    let (ask, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let api = Box::new(Fake(asked_for.clone()));
    // Both asked before it starts, so its first wait can't time out first.
    ask.send(Request::Look(Filter {
        needs_me: true,
        ..Filter::default()
    }))
    .unwrap();
    ask.send(Request::Focus("a".into())).unwrap();
    let t = thread::spawn(move || serve(api, &asked, &answer, Duration::from_millis(1)));
    // Its own looks keep the filter.
    let mut focused = false;
    for _ in 0..4 {
        match answers.recv().unwrap() {
            Reply::Done(r) => focused = r.is_ok(),
            Reply::Listing(r) => assert_eq!(r.unwrap().rows.len(), 1),
            r => panic!("{r:?}"),
        }
    }
    drop(answers);
    t.join().unwrap();
    let got = asked_for.lock().unwrap().clone();
    assert!(focused);
    assert_eq!(
        got[..3],
        ["look needs_me=true", "focus a", "look needs_me=true"]
    );
    assert!(got[3..].iter().all(|g| g == "look needs_me=true"));
}

#[test]
fn each_request_reaches_its_call_and_its_answer_comes_back() {
    let asked_for = Arc::new(Mutex::new(Vec::new()));
    let (ask, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let api = Box::new(Fake(asked_for.clone()));
    let d = Down {
        key: "a".into(),
        children: true,
        only: None,
    };
    for r in [
        Request::Send("a".into(), "go on".into()),
        Request::Resume("a".into()),
        Request::DownPreview(d.clone()),
        Request::Down(d.clone()),
        Request::SweepPreview,
        Request::Sweep(vec!["/w/x".into(), "/w/y".into()]),
        Request::StartOptions,
        Request::Start(Start {
            input: Some("n".into()),
            brief: "two\nlines".into(),
            ..Start::default()
        }),
    ] {
        ask.send(r).unwrap();
    }
    drop(ask);
    // Hung up once they're asked: it answers each, then returns.
    serve(api, &asked, &answer, Duration::from_secs(60));
    let got: Vec<String> = asked_for
        .lock()
        .unwrap()
        .iter()
        .filter(|g| !g.starts_with("look"))
        .cloned()
        .collect();
    assert_eq!(
        got,
        [
            "send a go on",
            "resume a",
            "down_preview a true",
            "down a true",
            "sweep_preview",
            "sweep /w/x,/w/y",
            "start_options",
            "start Some(\"n\") \"two\\nlines\"",
        ]
    );
    let kinds: Vec<&str> = answers
        .try_iter()
        .map(|r| match r {
            Reply::Listing(_) => "listing",
            Reply::Done(_) => "done",
            Reply::DownPreview(got, _) if got == d => "down preview",
            Reply::DownPreview(..) => "another's preview",
            Reply::SweepPreview(_) => "sweep preview",
            Reply::StartOptions(_) => "start options",
            Reply::Started(_) => "started",
        })
        .filter(|k| *k != "listing")
        .collect();
    assert_eq!(
        kinds,
        [
            "done",
            "done",
            "down preview",
            "done",
            "sweep preview",
            "done",
            "start options",
            "started",
        ]
    );
}

fn worktree(name: &str, verdict: Verdict) -> Worktree {
    Worktree {
        repo: "api".into(),
        path: format!("/w/{name}"),
        branch: Some(name.into()),
        verdict,
        why: format!("{} it", verdict.as_str()),
    }
}

#[test]
fn draws_a_teardowns_preview_and_its_keys() {
    let mut app = App::default();
    app.reply(app::Reply::Listing(Ok(listing(vec![session("a")]))));
    app.mode = app::Mode::Down {
        down: Down {
            key: "a".into(),
            children: false,
            only: None,
        },
        name: "a".into(),
        preview: None,
    };
    let got = screen(&app, 60, 10);
    assert_eq!(
        got[1],
        "┌ down a ──────────────────────────────────────────────────┐"
    );
    assert_eq!(
        got[2],
        "│looking…                                                  │"
    );
    // Nothing to say yes to yet.
    assert_eq!(got[8], "esc back");
    if let app::Mode::Down { preview, .. } = &mut app.mode {
        *preview = Some(Preview {
            lines: vec![
                "Tearing down a would:".into(),
                "  forget it in yo's session ledger (a)".into(),
            ],
            go: true,
            keys: vec!["a".into()],
        });
    }
    let got = screen(&app, 60, 10);
    assert_eq!(
        got[2],
        "│Tearing down a would:                                     │"
    );
    assert_eq!(
        got[3],
        "│  forget it in yo's session ledger (a)                    │"
    );
    assert_eq!(got[8], "y tear down · n/esc cancel");
}

#[test]
fn draws_sweeps_worktrees_with_their_boxes() {
    let mut app = App::default();
    let mut checked = std::collections::BTreeSet::new();
    checked.insert("/w/landed".to_string());
    app.mode = app::Mode::Sweep {
        sweep: Some(Sweep {
            rows: vec![
                worktree("landed", Verdict::Dead),
                worktree("work", Verdict::Stale),
                worktree("dirty", Verdict::Keep),
            ],
            notes: vec!["could not list PRs for o/api".into()],
        }),
        checked,
        at: 1,
        asking: false,
    };
    let got = screen(&app, 80, 10);
    let want = [
        "yo tui  sweep: 1 of 3 worktrees checked",
        "     VERDICT  REPO  WORKTREE  BRANCH  WHY",
        "[x]  DEAD     api   landed    landed  DEAD it",
        "[ ]  STALE    api   work      work    STALE it",
        "     KEEP     api   dirty     dirty   KEEP it",
        "",
        "could not list PRs for o/api",
        "",
        view::SWEEP_KEYS[0],
        view::SWEEP_KEYS[1],
    ];
    assert_eq!(got, want);
}

#[test]
fn a_refusal_of_several_lines_is_shown_whole() {
    let mut app = App::default();
    app.reply(app::Reply::Listing(Ok(listing(vec![session("a")]))));
    app.reply(app::Reply::Done(Err(Error(
        "refusing: these would be lost:\n        ?? notes.txt\n    Commit them.".into(),
    ))));
    let got = screen(&app, 40, 20);
    assert_eq!(
        got[16..18],
        [
            "refusing: these would be lost: ??",
            "notes.txt Commit them."
        ]
    );
}

#[test]
fn draws_the_new_sessions_form() {
    use crate::app::{Field, Form, Mode};
    let mut app = App::default();
    app.reply(Reply::Listing(Ok(listing(vec![session("a")]))));
    let options = StartOptions {
        repos: vec!["api".into()],
        profiles: vec!["work".into()],
        harnesses: vec!["claude".into(), "codex".into()],
        default_repo: None,
    };
    app.mode = Mode::Start {
        options: Some(options),
        form: Form {
            field: Field::Input,
            place: 1,
            harness: 2,
            background: true,
            title: "A title".into(),
            input: "issue_5".into(),
            ..Form::default()
        },
    };
    let s = screen(&app, 70, 14);
    assert_eq!(
        s[1..9],
        [
            "┌ new session ───────────────────────────────────────────────────────┐",
            "│  repo/profile  repo api                                            │",
            "│  harness       codex                                               │",
            "│  runs in       the background (yo --bg)                            │",
            "│  model                                                             │",
            "│  title         A title                                             │",
            "│> name or URL   issue_5▏                                            │",
            "│  brief         written next, in your editor                        │",
        ]
    );
    assert_eq!(
        s[12..],
        [
            "enter write the brief in your editor, then start · esc cancel",
            "tab/↑↓ field · ←→ choose · type to fill in",
        ]
    );
}
