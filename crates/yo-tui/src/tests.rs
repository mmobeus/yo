use std::sync::{Arc, Mutex};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use yo_proto::{Done, Error, Listing, Pr, Session, State};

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
        "",
        "",
        "┌ a · claude ──────────────────────────────────────────────────────────────────────────────────────┐",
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
        view::KEYS,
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
        self.0.lock().unwrap().push(format!("focus {key}"));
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
            Reply::Focused(r) => focused = r.is_ok(),
            Reply::Listing(r) => assert_eq!(r.unwrap().rows.len(), 1),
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
