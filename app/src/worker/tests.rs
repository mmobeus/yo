use std::sync::{Arc, Mutex};

use yo_proto::{
    Done, Down, History, Message, MessageFilter, Preview, Session, Start, StartOptions, State,
    Sweep,
};

use super::*;

/// An API whose listing says `needs` sessions need you (or fails, with
/// `None`), and which says what it was asked.
struct Fake {
    needs: Option<usize>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn no(&self, what: &str) -> Error {
        self.asked.lock().unwrap().push(what.into());
        Error(format!("{what}: not in this fake"))
    }
}

impl Api for Fake {
    fn sessions(&mut self, _: &Filter) -> Result<Listing, Error> {
        self.asked.lock().unwrap().push("sessions".into());
        let needs_you = self.needs.ok_or_else(|| Error("yo _api is gone".into()))?;
        Ok(Listing {
            needs_you,
            ..Listing::default()
        })
    }
    fn focus(&mut self, key: &str) -> Result<Done, Error> {
        self.asked.lock().unwrap().push(format!("focus {key}"));
        Ok(Done {
            notes: vec![format!("focused {key}")],
        })
    }
    fn send(&mut self, _: &str, _: &str) -> Result<Done, Error> {
        Err(self.no("send"))
    }
    fn resume(&mut self, _: &str) -> Result<Done, Error> {
        Err(self.no("resume"))
    }
    fn down_preview(&mut self, _: &Down) -> Result<Preview, Error> {
        Err(self.no("down_preview"))
    }
    fn down(&mut self, _: &Down) -> Result<Done, Error> {
        Err(self.no("down"))
    }
    fn sweep_preview(&mut self) -> Result<Sweep, Error> {
        Err(self.no("sweep_preview"))
    }
    fn sweep(&mut self, _: &[String]) -> Result<Done, Error> {
        Err(self.no("sweep"))
    }
    fn start_options(&mut self) -> Result<StartOptions, Error> {
        Err(self.no("start_options"))
    }
    fn start(&mut self, _: &Start) -> Result<Done, Error> {
        Err(self.no("start"))
    }
    fn messages(&mut self, _: &MessageFilter) -> Result<Vec<Message>, Error> {
        Err(self.no("messages"))
    }
    fn history(&mut self, _: &str) -> Result<History, Error> {
        Err(self.no("history"))
    }
}

/// A worker over a [`Fake`] that looks only once (the next look is an
/// hour away), and the looks it hands on.
fn worker(needs: Option<usize>) -> (Worker, mpsc::Receiver<Look>, Arc<Mutex<Vec<String>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let fake = Fake {
        needs,
        asked: asked.clone(),
    };
    let (tx, looks) = mpsc::channel();
    let w = Worker::start(Box::new(fake), Duration::from_secs(3600), move |look| {
        let _ = tx.send(look);
    });
    (w, looks, asked)
}

#[test]
fn it_looks_at_once_and_the_title_counts_those_that_need_you() {
    let (_w, looks, _) = worker(Some(2));
    let look = looks.recv().unwrap();
    assert_eq!(look.listing.as_ref().map(|l| l.needs_you), Some(2));
    assert_eq!(look.title(), "yo 2");

    let (_w, looks, _) = worker(Some(0));
    assert_eq!(looks.recv().unwrap().title(), "yo");
}

#[test]
fn a_look_that_fails_says_why_and_the_title_says_so() {
    let (_w, looks, _) = worker(None);
    let look = looks.recv().unwrap();
    assert_eq!(
        (look.listing, look.error.as_deref()),
        (None, Some("yo _api is gone"))
    );
    let failed = Look {
        listing: None,
        error: Some("x".into()),
    };
    assert_eq!(failed.title(), "yo ?");
}

#[test]
fn a_call_is_made_on_the_api_after_the_look_and_its_answer_comes_back() {
    let (w, looks, asked) = worker(Some(0));
    let done = w.call(|api| api.focus("a")).unwrap().unwrap();
    assert_eq!(done.notes, ["focused a"]);
    let refused = w.call(|api| api.resume("a")).unwrap();
    assert_eq!(refused, Err(Error("resume: not in this fake".into())));
    looks.recv().unwrap();
    assert_eq!(*asked.lock().unwrap(), ["sessions", "focus a", "resume"]);
}

/// A directory of its own under the system's temporary one, removed when
/// dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("yo-app-{}-{name}", std::process::id()));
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

#[test]
fn the_yo_it_runs_is_the_one_beside_its_bundle_else_paths() {
    let dir = Scratch::new("beside");
    let exe = dir.0.join("yo.app/Contents/MacOS/yo-app");
    assert_eq!(yo_beside(Some(&exe)), PathBuf::from("yo"));
    std::fs::write(dir.0.join("yo"), "").unwrap();
    assert_eq!(yo_beside(Some(&exe)), dir.0.join("yo"));
    // Not in a bundle (a bare `cargo build`), or no exe: PATH's.
    let bare = dir.0.join("a/b/c/yo-app");
    assert_eq!(yo_beside(Some(&bare)), PathBuf::from("yo"));
    assert_eq!(yo_beside(None), PathBuf::from("yo"));
}

/// A listing of `(key, state)` rows.
fn listing(rows: &[(&str, State)]) -> Listing {
    Listing {
        rows: rows
            .iter()
            .map(|(key, state)| Session {
                key: (*key).into(),
                state: *state,
                state_words: format!("{state:?}"),
                since: None,
                name: (*key != "anon").then(|| format!("n-{key}")),
                title: (*key == "a").then(|| "Fix it".into()),
                brief: None,
                repo: None,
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
                worktree: "/w".into(),
                started_by: None,
            })
            .collect(),
        notify: true,
        ..Listing::default()
    }
}

#[test]
fn only_a_session_that_comes_to_need_you_is_notified() {
    let first = listing(&[("a", State::NeedsYou), ("b", State::Working)]);
    // The first look: those waiting already aren't news.
    assert_eq!(notes(None, &first, true), []);
    let next = listing(&[
        ("a", State::NeedsYou),
        ("b", State::Stuck),
        ("c", State::Idle),
        ("anon", State::NeedsYou),
    ]);
    let shown = notes(Some(&first), &next, true);
    let got: Vec<(&str, &str, &str)> = shown
        .iter()
        .map(|n| (n.key.as_str(), n.title.as_str(), n.body.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("b", "yo: n-b needs you", "Stuck"),
            ("anon", "yo: a session needs you", "NeedsYou"),
        ]
    );
    // Answered, then waiting again: notified again.
    let answered = listing(&[("a", State::Working)]);
    let again = listing(&[("a", State::NeedsYou)]);
    let shown = notes(Some(&answered), &again, true);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].title.as_str(), shown[0].body.as_str()),
        ("yo: n-a needs you", "NeedsYou · Fix it")
    );
}

#[test]
fn nothing_is_notified_unless_the_app_holds_its_socket_and_notify_is_on() {
    let before = listing(&[("a", State::Working)]);
    let next = listing(&[("a", State::NeedsYou)]);
    assert_eq!(notes(Some(&before), &next, true).len(), 1);
    // yo's hook notifies, then.
    assert_eq!(notes(Some(&before), &next, false), []);
    // `defaults.notify` off.
    let off = Listing {
        notify: false,
        ..next.clone()
    };
    assert_eq!(notes(Some(&before), &off, true), []);
}
