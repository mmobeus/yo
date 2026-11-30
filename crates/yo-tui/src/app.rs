//! What the TUI holds between frames, and what each key does to it.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use yo_proto::{Done, Error, Filter, Listing, Session};

/// What the TUI asks the API for (on the worker's thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Look again, with this filter from now on.
    Look(Filter),
    /// Bring this session's tab to the front.
    Focus(String),
}

/// What came back.
#[derive(Debug)]
pub enum Reply {
    Listing(Result<Listing, Error>),
    Focused(Result<Done, Error>),
}

#[derive(Debug, Default)]
pub struct App {
    /// The latest look; `None` before the first.
    pub listing: Option<Listing>,
    /// Why the latest look failed, if it did.
    pub error: Option<String>,
    pub filter: Filter,
    /// The selected row, and its session (kept across looks by its key).
    pub selected: usize,
    selected_key: Option<String>,
    /// What the last request said, for the footer.
    pub message: Option<String>,
    pub quit: bool,
}

impl App {
    /// The selected session, if any rows are shown.
    pub fn session(&self) -> Option<&Session> {
        self.listing.as_ref()?.rows.get(self.selected)
    }

    fn rows(&self) -> usize {
        self.listing.as_ref().map_or(0, |l| l.rows.len())
    }

    fn select(&mut self, i: usize) {
        self.selected = i.min(self.rows().saturating_sub(1));
        self.selected_key = self.session().map(|s| s.key.clone());
    }

    /// A key pressed: what changes, and what to ask for.
    pub fn key(&mut self, k: KeyEvent) -> Option<Request> {
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            if k.code == KeyCode::Char('c') {
                self.quit = true;
            }
            return None;
        }
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => self.select(self.selected + 1),
            KeyCode::Up | KeyCode::Char('k') => self.select(self.selected.saturating_sub(1)),
            KeyCode::Enter => {
                let key = self.session()?.key.clone();
                self.message = None;
                return Some(Request::Focus(key));
            }
            KeyCode::Char('!') => {
                self.filter.needs_me = !self.filter.needs_me;
                return Some(Request::Look(self.filter.clone()));
            }
            KeyCode::Char('r') => {
                let repos = self.listing.as_ref().map(|l| l.repos.clone());
                self.filter.repo = next(&repos.unwrap_or_default(), self.filter.repo.as_ref());
                return Some(Request::Look(self.filter.clone()));
            }
            KeyCode::Char('h') => {
                let hs = self.listing.as_ref().map(|l| l.harnesses.clone());
                self.filter.harness = next(&hs.unwrap_or_default(), self.filter.harness.as_ref());
                return Some(Request::Look(self.filter.clone()));
            }
            _ => {}
        }
        None
    }

    /// The worker's answer.
    pub fn reply(&mut self, r: Reply) {
        match r {
            Reply::Listing(Ok(l)) => {
                self.error = None;
                let at = self
                    .selected_key
                    .as_ref()
                    .and_then(|k| l.rows.iter().position(|s| &s.key == k));
                self.listing = Some(l);
                self.select(at.unwrap_or(self.selected));
            }
            Reply::Listing(Err(e)) => self.error = Some(e.0),
            Reply::Focused(Ok(d)) => self.message = Some(d.notes.join(" ")),
            Reply::Focused(Err(e)) => self.message = Some(e.0),
        }
    }
}

/// The choice after `now` among `all`, then none, then the first again.
fn next(all: &[String], now: Option<&String>) -> Option<String> {
    match now {
        None => all.first().cloned(),
        Some(n) => all
            .iter()
            .position(|a| a == n)
            .and_then(|i| all.get(i + 1))
            .cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{listing, session};

    fn press(app: &mut App, code: KeyCode) -> Option<Request> {
        app.key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn moving_stays_on_the_session_across_looks() {
        let mut app = App::default();
        app.reply(Reply::Listing(Ok(listing(vec![
            session("a"),
            session("b"),
            session("c"),
        ]))));
        assert_eq!(app.session().unwrap().key, "a");
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.session().unwrap().key, "c");
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.session().unwrap().key, "b");
        // b moves up a row: still b.
        app.reply(Reply::Listing(Ok(listing(vec![
            session("b"),
            session("c"),
        ]))));
        assert_eq!((app.selected, &*app.session().unwrap().key), (0, "b"));
        // b's gone: the row it was on, or the last.
        app.reply(Reply::Listing(Ok(listing(vec![session("c")]))));
        assert_eq!(app.session().unwrap().key, "c");
        app.reply(Reply::Listing(Ok(listing(vec![]))));
        assert!(app.session().is_none());
        assert_eq!(press(&mut app, KeyCode::Enter), None);
    }

    #[test]
    fn enter_focuses_and_says_what_happened() {
        let mut app = App::default();
        app.reply(Reply::Listing(Ok(listing(vec![
            session("a"),
            session("b"),
        ]))));
        press(&mut app, KeyCode::Down);
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            Some(Request::Focus("b".into()))
        );
        app.reply(Reply::Focused(Ok(Done {
            notes: vec!["b is running: brought its tab forward".into()],
        })));
        assert_eq!(
            app.message.as_deref(),
            Some("b is running: brought its tab forward")
        );
        app.reply(Reply::Focused(Err(Error("b isn't running".into()))));
        assert_eq!(app.message.as_deref(), Some("b isn't running"));
    }

    #[test]
    fn filters_cycle_through_what_there_is() {
        let mut app = App::default();
        let mut l = listing(vec![session("a")]);
        l.repos = vec!["api".into(), "web".into()];
        l.harnesses = vec!["claude".into(), "codex".into()];
        app.reply(Reply::Listing(Ok(l)));
        let look = |f: &Filter| Some(Request::Look(f.clone()));
        let mut want = Filter {
            needs_me: true,
            ..Filter::default()
        };
        assert_eq!(press(&mut app, KeyCode::Char('!')), look(&want));
        want.repo = Some("api".into());
        assert_eq!(press(&mut app, KeyCode::Char('r')), look(&want));
        want.repo = Some("web".into());
        assert_eq!(press(&mut app, KeyCode::Char('r')), look(&want));
        want.repo = None;
        assert_eq!(press(&mut app, KeyCode::Char('r')), look(&want));
        want.harness = Some("claude".into());
        assert_eq!(press(&mut app, KeyCode::Char('h')), look(&want));
        want.needs_me = false;
        assert_eq!(press(&mut app, KeyCode::Char('!')), look(&want));
    }

    #[test]
    fn q_esc_and_ctrl_c_quit() {
        for k in [
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ] {
            let mut app = App::default();
            app.key(k);
            assert!(app.quit);
        }
        let mut app = App::default();
        // A key it doesn't use.
        press(&mut app, KeyCode::Char('x'));
        assert!(!app.quit);
    }
}
