//! What the TUI holds between frames, and what each key does to it. It
//! keeps no yo logic: what to send, resume, tear down, sweep or start, and
//! whether that's allowed, is the API's to say.

use std::collections::BTreeSet;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use yo_proto::{
    Done, Down, Error, Filter, Listing, Preview, Session, Start, StartOptions, Sweep, Verdict,
};

/// What the TUI asks the API for (on the worker's thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Look again, with this filter from now on.
    Look(Filter),
    /// Bring this session's tab to the front.
    Focus(String),
    /// Send a session (by key) a message.
    Send(String, String),
    Resume(String),
    DownPreview(Down),
    Down(Down),
    SweepPreview,
    /// Remove these worktrees.
    Sweep(Vec<String>),
    StartOptions,
    Start(Start),
}

/// What came back.
#[derive(Debug)]
pub enum Reply {
    Listing(Result<Listing, Error>),
    /// What a focus, send, resume, down or sweep did.
    Done(Result<Done, Error>),
    DownPreview(Down, Result<Preview, Error>),
    SweepPreview(Result<Sweep, Error>),
    StartOptions(Result<StartOptions, Error>),
    /// What a start did.
    Started(Result<Done, Error>),
}

/// What the keys act on: the list, or something over it.
#[derive(Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    List,
    /// Typing a message for session `key`.
    Send {
        key: String,
        name: String,
        text: String,
    },
    /// A teardown's preview, waiting for a yes (`None` until it comes).
    Down {
        down: Down,
        name: String,
        preview: Option<Preview>,
    },
    /// The worktrees sweep found (`None` until they come), and those checked
    /// (by path). `asking`: waiting for a yes to remove them.
    Sweep {
        sweep: Option<Sweep>,
        checked: BTreeSet<String>,
        at: usize,
        asking: bool,
    },
    /// The new session's form, over what it can be started with (`None`
    /// until they come).
    Start {
        options: Option<StartOptions>,
        form: Form,
    },
}

/// What a new session is started with, as the form has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    pub field: Field,
    /// Which of [`places`]: inferred, a repo or a profile.
    pub place: usize,
    /// 0 for the config's, else `options.harnesses[harness - 1]`.
    pub harness: usize,
    /// In the background (`yo --bg`), rather than in a tab.
    pub background: bool,
    pub model: String,
    pub title: String,
    /// A name, or an issue's or PR's URL.
    pub input: String,
    /// The brief, kept from a start that failed, to edit again.
    pub brief: Option<String>,
}

/// The form's fields, in order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
    #[default]
    Place,
    Harness,
    Runs,
    Model,
    Title,
    Input,
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Place,
        Field::Harness,
        Field::Runs,
        Field::Model,
        Field::Title,
        Field::Input,
    ];

    fn step(self, by: isize) -> Field {
        let at = Field::ALL.iter().position(|f| *f == self).unwrap_or(0);
        let n = Field::ALL.len().cast_signed();
        Field::ALL[(at.cast_signed() + by).rem_euclid(n).cast_unsigned()]
    }
}

/// Where a session can go, as the form offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Neither `--repo` nor `--profile`: as `yo` infers it.
    Inferred,
    Repo(String),
    Profile(String),
}

/// Every place, inferred first.
pub fn places(o: &StartOptions) -> Vec<Place> {
    std::iter::once(Place::Inferred)
        .chain(o.repos.iter().cloned().map(Place::Repo))
        .chain(o.profiles.iter().cloned().map(Place::Profile))
        .collect()
}

impl Form {
    /// A new form: the default repo, if there is one.
    fn new(o: &StartOptions) -> Form {
        let place = o
            .default_repo
            .as_ref()
            .and_then(|d| places(o).iter().position(|p| *p == Place::Repo(d.clone())))
            .unwrap_or(0);
        Form {
            place,
            ..Form::default()
        }
    }

    /// The start this form asks for, with `brief`.
    pub fn start(&self, o: &StartOptions, brief: String) -> Start {
        let text = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let (repo, profile) = match places(o).get(self.place) {
            Some(Place::Repo(r)) => (Some(r.clone()), None),
            Some(Place::Profile(p)) => (None, Some(p.clone())),
            _ => (None, None),
        };
        Start {
            repo,
            profile,
            harness: self
                .harness
                .checked_sub(1)
                .and_then(|i| o.harnesses.get(i).cloned()),
            model: text(&self.model),
            background: self.background,
            title: text(&self.title),
            input: text(&self.input),
            brief,
            from: None,
        }
    }

    /// The field being typed into, if it's text.
    fn text(&mut self) -> Option<&mut String> {
        match self.field {
            Field::Model => Some(&mut self.model),
            Field::Title => Some(&mut self.title),
            Field::Input => Some(&mut self.input),
            Field::Place | Field::Harness | Field::Runs => None,
        }
    }

    /// The next (or previous) choice in a field that has them.
    fn choose(&mut self, o: &StartOptions, by: isize) {
        if self.field == Field::Runs {
            self.background = !self.background;
            return;
        }
        let (at, n) = match self.field {
            Field::Place => (&mut self.place, places(o).len()),
            Field::Harness => (&mut self.harness, o.harnesses.len() + 1),
            _ => return,
        };
        let n = n.cast_signed();
        *at = ((*at).cast_signed() + by).rem_euclid(n).cast_unsigned();
    }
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
    pub mode: Mode,
    /// What the last request said, for the footer.
    pub message: Option<String>,
    pub quit: bool,
    /// A form whose brief is to be written in the editor, next frame (the
    /// terminal is the editor's while it runs).
    pub editing: Option<(StartOptions, Form)>,
    /// A start asked for, until it's answered: one that fails brings its
    /// form back, brief and all.
    starting: Option<(StartOptions, Form)>,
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

    /// The selected session's key and name.
    fn chosen(&self) -> Option<(String, String)> {
        let s = self.session()?;
        Some((
            s.key.clone(),
            s.name.clone().unwrap_or_else(|| s.key.clone()),
        ))
    }

    /// A key pressed: what changes, and what to ask for.
    pub fn key(&mut self, k: KeyEvent) -> Option<Request> {
        if k.modifiers.contains(KeyModifiers::CONTROL) {
            if k.code == KeyCode::Char('c') {
                self.quit = true;
            }
            return None;
        }
        match std::mem::take(&mut self.mode) {
            Mode::List => self.list_key(k.code),
            Mode::Send { key, name, text } => self.send_key(k.code, key, name, text),
            Mode::Down {
                down,
                name,
                preview,
            } => self.down_key(k.code, down, name, preview),
            Mode::Sweep {
                sweep,
                checked,
                at,
                asking,
            } => self.sweep_key(k.code, sweep, checked, at, asking),
            Mode::Start { options, form } => self.start_key(k.code, options, form),
        }
    }

    fn list_key(&mut self, code: KeyCode) -> Option<Request> {
        match code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') => self.select(self.selected + 1),
            KeyCode::Up | KeyCode::Char('k') => self.select(self.selected.saturating_sub(1)),
            KeyCode::Enter => {
                let key = self.session()?.key.clone();
                self.message = None;
                return Some(Request::Focus(key));
            }
            KeyCode::Char('m') => {
                let (key, name) = self.chosen()?;
                self.message = None;
                self.mode = Mode::Send {
                    key,
                    name,
                    text: String::new(),
                };
            }
            KeyCode::Char('u') => {
                let (key, name) = self.chosen()?;
                self.message = Some(format!("resuming {name}…"));
                return Some(Request::Resume(key));
            }
            KeyCode::Char(c @ ('d' | 'D')) => {
                let (key, name) = self.chosen()?;
                let down = Down {
                    key,
                    children: c == 'D',
                    only: None,
                };
                self.message = None;
                self.mode = Mode::Down {
                    down: down.clone(),
                    name,
                    preview: None,
                };
                return Some(Request::DownPreview(down));
            }
            KeyCode::Char('S') => {
                self.message = None;
                self.mode = Mode::Sweep {
                    sweep: None,
                    checked: BTreeSet::new(),
                    at: 0,
                    asking: false,
                };
                return Some(Request::SweepPreview);
            }
            KeyCode::Char('n') => {
                self.message = None;
                self.mode = Mode::Start {
                    options: None,
                    form: Form::default(),
                };
                return Some(Request::StartOptions);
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

    fn send_key(
        &mut self,
        code: KeyCode,
        key: String,
        name: String,
        mut text: String,
    ) -> Option<Request> {
        match code {
            KeyCode::Esc => return None,
            KeyCode::Enter if !text.trim().is_empty() => {
                self.message = Some(format!("sending to {name}…"));
                return Some(Request::Send(key, text));
            }
            KeyCode::Backspace => {
                text.pop();
            }
            KeyCode::Char(c) => text.push(c),
            _ => {}
        }
        self.mode = Mode::Send { key, name, text };
        None
    }

    fn down_key(
        &mut self,
        code: KeyCode,
        down: Down,
        name: String,
        preview: Option<Preview>,
    ) -> Option<Request> {
        match code {
            KeyCode::Esc | KeyCode::Char('n' | 'q') => None,
            KeyCode::Char('y') if preview.as_ref().is_some_and(|p| p.go) => {
                self.message = Some(format!("tearing down {name}…"));
                // Only what the preview showed.
                let only = preview.map(|p| p.keys).filter(|_| down.children);
                Some(Request::Down(Down { only, ..down }))
            }
            _ => {
                self.mode = Mode::Down {
                    down,
                    name,
                    preview,
                };
                None
            }
        }
    }

    fn sweep_key(
        &mut self,
        code: KeyCode,
        sweep: Option<Sweep>,
        mut checked: BTreeSet<String>,
        mut at: usize,
        mut asking: bool,
    ) -> Option<Request> {
        let rows = sweep.as_ref().map_or(&[][..], |s| &s.rows[..]);
        if asking {
            match code {
                KeyCode::Char('y') => {
                    let n = checked.len();
                    self.message = Some(format!(
                        "removing {n} worktree{}…",
                        if n == 1 { "" } else { "s" }
                    ));
                    return Some(Request::Sweep(checked.into_iter().collect()));
                }
                _ => asking = false,
            }
        } else {
            match code {
                KeyCode::Esc | KeyCode::Char('q') => return None,
                KeyCode::Down | KeyCode::Char('j') => {
                    at = (at + 1).min(rows.len().saturating_sub(1));
                }
                KeyCode::Up | KeyCode::Char('k') => at = at.saturating_sub(1),
                // Only what sweep could remove can be checked.
                KeyCode::Char(' ') => {
                    if let Some(w) = rows.get(at).filter(|w| w.verdict != Verdict::Keep)
                        && !checked.remove(&w.path)
                    {
                        checked.insert(w.path.clone());
                    }
                }
                KeyCode::Char('a') => checked.extend(
                    rows.iter()
                        .filter(|w| w.verdict == Verdict::Dead)
                        .map(|w| w.path.clone()),
                ),
                KeyCode::Enter if !checked.is_empty() => asking = true,
                _ => {}
            }
        }
        self.mode = Mode::Sweep {
            sweep,
            checked,
            at,
            asking,
        };
        None
    }

    fn start_key(
        &mut self,
        code: KeyCode,
        options: Option<StartOptions>,
        mut form: Form,
    ) -> Option<Request> {
        match (code, &options) {
            (KeyCode::Esc, _) => return None,
            (KeyCode::Enter, Some(o)) => {
                self.message = None;
                self.editing = Some((o.clone(), form));
                return None;
            }
            (KeyCode::Tab | KeyCode::Down, _) => form.field = form.field.step(1),
            (KeyCode::BackTab | KeyCode::Up, _) => form.field = form.field.step(-1),
            (KeyCode::Right, Some(o)) => form.choose(o, 1),
            (KeyCode::Left, Some(o)) => form.choose(o, -1),
            (KeyCode::Backspace, _) => {
                if let Some(t) = form.text() {
                    t.pop();
                }
            }
            (KeyCode::Char(c), _) => {
                if let Some(t) = form.text() {
                    t.push(c);
                }
            }
            _ => {}
        }
        self.mode = Mode::Start { options, form };
        None
    }

    /// The brief came back from the editor (`None`: nothing written), or
    /// it couldn't be run: start with it, or back to the form, saying why.
    pub fn edited(&mut self, brief: Result<Option<String>, String>) -> Option<Request> {
        let (options, mut form) = self.editing.take()?;
        match brief {
            Ok(Some(b)) => {
                let start = form.start(&options, b.clone());
                self.message = Some(format!(
                    "starting {}…",
                    start.input.as_deref().unwrap_or("a session")
                ));
                form.brief = Some(b);
                self.starting = Some((options, form));
                return Some(Request::Start(start));
            }
            Ok(None) => self.message = Some("no brief written: nothing started".into()),
            Err(e) => self.message = Some(e),
        }
        self.mode = Mode::Start {
            options: Some(options),
            form,
        };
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
            Reply::Done(Ok(d)) => self.message = Some(d.notes.join(" · ")),
            Reply::Done(Err(e)) => self.message = Some(e.0),
            // Only the one still on screen: Esc may have left it.
            Reply::DownPreview(d, r) => {
                if let Mode::Down { down, preview, .. } = &mut self.mode
                    && *down == d
                {
                    match r {
                        Ok(p) => *preview = Some(p),
                        Err(e) => {
                            self.mode = Mode::List;
                            self.message = Some(e.0);
                        }
                    }
                }
            }
            Reply::StartOptions(r) => {
                if let Mode::Start { options, form } = &mut self.mode
                    && options.is_none()
                {
                    match r {
                        // What's been typed already stays.
                        Ok(o) => {
                            form.place = Form::new(&o).place;
                            *options = Some(o);
                        }
                        Err(e) => {
                            self.mode = Mode::List;
                            self.message = Some(e.0);
                        }
                    }
                }
            }
            Reply::Started(r) => {
                let tried = self.starting.take();
                match r {
                    Ok(d) => self.message = Some(d.notes.join(" · ")),
                    Err(e) => {
                        self.message = Some(e.0);
                        // Back to the form, unless something else is on
                        // screen by now.
                        if let (Mode::List, Some((o, form))) = (&self.mode, tried) {
                            self.mode = Mode::Start {
                                options: Some(o),
                                form,
                            };
                        }
                    }
                }
            }
            Reply::SweepPreview(r) => {
                if let Mode::Sweep { sweep, .. } = &mut self.mode {
                    match r {
                        Ok(s) => *sweep = Some(s),
                        Err(e) => {
                            self.mode = Mode::List;
                            self.message = Some(e.0);
                        }
                    }
                }
            }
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
        app.reply(Reply::Done(Ok(Done {
            notes: vec!["b is running: brought its tab forward".into()],
        })));
        assert_eq!(
            app.message.as_deref(),
            Some("b is running: brought its tab forward")
        );
        app.reply(Reply::Done(Err(Error("b isn't running".into()))));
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

    fn two() -> App {
        let mut app = App::default();
        app.reply(Reply::Listing(Ok(listing(vec![
            session("a"),
            session("b"),
        ]))));
        press(&mut app, KeyCode::Down);
        app
    }

    fn typed(app: &mut App, s: &str) {
        for c in s.chars() {
            assert_eq!(press(app, KeyCode::Char(c)), None);
        }
    }

    #[test]
    fn m_types_a_message_and_enter_sends_it() {
        let mut app = two();
        assert_eq!(press(&mut app, KeyCode::Char('m')), None);
        // Keys the list uses are text here.
        typed(&mut app, "quit dj!x");
        press(&mut app, KeyCode::Backspace);
        assert!(!app.quit);
        assert_eq!(
            press(&mut app, KeyCode::Enter),
            Some(Request::Send("b".into(), "quit dj!".into()))
        );
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("sending to b…"));
        app.reply(Reply::Done(Ok(Done {
            notes: vec!["typed into b's tab".into(), "brought it forward".into()],
        })));
        assert_eq!(
            app.message.as_deref(),
            Some("typed into b's tab · brought it forward")
        );
        // Nothing to send, and Esc: nothing asked.
        press(&mut app, KeyCode::Char('m'));
        typed(&mut app, "  ");
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert!(matches!(app.mode, Mode::Send { .. }));
        assert_eq!(press(&mut app, KeyCode::Esc), None);
        assert_eq!((&app.mode, app.quit), (&Mode::List, false));
    }

    #[test]
    fn u_resumes_the_selected_session() {
        let mut app = two();
        assert_eq!(
            press(&mut app, KeyCode::Char('u')),
            Some(Request::Resume("b".into()))
        );
        app.reply(Reply::Done(Err(Error(
            "b is already running (pid 4)".into(),
        ))));
        assert_eq!(app.message.as_deref(), Some("b is already running (pid 4)"));
    }

    #[test]
    fn down_asks_for_a_yes_only_once_its_preview_says_it_can_go() {
        let mut app = two();
        let b = |children| Down {
            key: "b".into(),
            children,
            only: None,
        };
        assert_eq!(
            press(&mut app, KeyCode::Char('d')),
            Some(Request::DownPreview(b(false)))
        );
        // No preview yet: y does nothing.
        assert_eq!(press(&mut app, KeyCode::Char('y')), None);
        app.reply(Reply::DownPreview(
            b(false),
            Ok(Preview {
                lines: vec!["Tearing down b would:".into()],
                go: true,
                keys: vec!["b".into()],
            }),
        ));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            Some(Request::Down(b(false)))
        );
        assert_eq!(app.mode, Mode::List);

        // Children: y tears down only those the preview showed.
        press(&mut app, KeyCode::Char('D'));
        app.reply(Reply::DownPreview(
            b(true),
            Ok(Preview {
                lines: vec!["Tearing down c would:".into()],
                go: true,
                keys: vec!["c".into()],
            }),
        ));
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            Some(Request::Down(Down {
                only: Some(vec!["c".into()]),
                ..b(true)
            }))
        );

        // Children, with nothing to tear down: only back.
        press(&mut app, KeyCode::Char('D'));
        app.reply(Reply::DownPreview(
            b(true),
            Ok(Preview {
                lines: vec!["nothing to tear down.".into()],
                go: false,
                keys: vec![],
            }),
        ));
        assert_eq!(press(&mut app, KeyCode::Char('y')), None);
        assert!(matches!(app.mode, Mode::Down { .. }));
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.mode, Mode::List);

        // Refused: back to the list, saying why.
        press(&mut app, KeyCode::Char('d'));
        app.reply(Reply::DownPreview(
            b(false),
            Err(Error("refusing: b is still working".into())),
        ));
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("refusing: b is still working"));
        // A preview that comes after Esc left it is dropped.
        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Char('n'));
        app.reply(Reply::DownPreview(b(false), Ok(Preview::default())));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn sweep_checks_only_what_it_could_remove_and_asks_first() {
        use yo_proto::{Sweep, Verdict, Worktree};
        let wt = |name: &str, verdict| Worktree {
            repo: "api".into(),
            path: format!("/w/{name}"),
            branch: None,
            verdict,
            why: String::new(),
        };
        let mut app = two();
        assert_eq!(
            press(&mut app, KeyCode::Char('S')),
            Some(Request::SweepPreview)
        );
        // Before the listing comes, there's nothing to check.
        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Enter);
        assert!(matches!(&app.mode, Mode::Sweep { asking: false, .. }));
        app.reply(Reply::SweepPreview(Ok(Sweep {
            rows: vec![
                wt("dead1", Verdict::Dead),
                wt("stale", Verdict::Stale),
                wt("kept", Verdict::Keep),
                wt("dead2", Verdict::Dead),
            ],
            notes: vec![],
        })));
        let checked = |app: &App| match &app.mode {
            Mode::Sweep { checked, .. } => checked.iter().cloned().collect::<Vec<_>>(),
            m => panic!("{m:?}"),
        };
        // The stale one, then the kept one (which can't be), then the stale
        // one again (unchecked).
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(checked(&app), ["/w/stale"]);
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(checked(&app), Vec::<String>::new());
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(checked(&app), ["/w/dead1", "/w/dead2"]);
        // Asked first; any key but y goes back.
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert_eq!(press(&mut app, KeyCode::Char('n')), None);
        assert!(matches!(&app.mode, Mode::Sweep { asking: false, .. }));
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            press(&mut app, KeyCode::Char('y')),
            Some(Request::Sweep(vec!["/w/dead1".into(), "/w/dead2".into()]))
        );
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("removing 2 worktrees…"));
        // Esc leaves the sweep, and a failed look says why.
        press(&mut app, KeyCode::Char('S'));
        press(&mut app, KeyCode::Esc);
        assert_eq!((&app.mode, app.quit), (&Mode::List, false));
        press(&mut app, KeyCode::Char('S'));
        app.reply(Reply::SweepPreview(Err(Error("unknown repo(s): x".into()))));
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("unknown repo(s): x"));
    }

    fn options() -> StartOptions {
        StartOptions {
            repos: vec!["api".into(), "web".into()],
            profiles: vec!["work".into()],
            harnesses: vec!["codex".into(), "claude".into()],
            default_repo: Some("web".into()),
        }
    }

    /// `n`, with the options come back.
    fn form() -> App {
        let mut app = two();
        assert_eq!(
            press(&mut app, KeyCode::Char('n')),
            Some(Request::StartOptions)
        );
        app.reply(Reply::StartOptions(Ok(options())));
        app
    }

    fn the_form(app: &App) -> &Form {
        match &app.mode {
            Mode::Start { form, .. } => form,
            m => panic!("{m:?}"),
        }
    }

    #[test]
    fn n_fills_in_a_form_and_its_brief_comes_from_the_editor() {
        let mut app = two();
        press(&mut app, KeyCode::Char('n'));
        // Before the options come, enter does nothing, and typing is kept.
        press(&mut app, KeyCode::Enter);
        assert!(app.editing.is_none());
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Tab);
        typed(&mut app, "op");
        app.reply(Reply::StartOptions(Ok(options())));
        assert_eq!(the_form(&app).model, "op");
        typed(&mut app, "us");
        press(&mut app, KeyCode::BackTab);
        press(&mut app, KeyCode::BackTab);
        press(&mut app, KeyCode::BackTab);
        // It starts on the default repo.
        assert_eq!(
            places(&options())[the_form(&app).place],
            Place::Repo("web".into())
        );
        // ← to api; → twice past web to the profile.
        press(&mut app, KeyCode::Left);
        assert_eq!(the_form(&app).place, 1);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        // Letters on a choice do nothing; the list's keys aren't keys here.
        typed(&mut app, "q");
        assert!(!app.quit);
        press(&mut app, KeyCode::Tab);
        // The config's harness, then codex, then claude.
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Down);
        // In a tab, or the background: either way round.
        assert_eq!(the_form(&app).field, Field::Runs);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Left);
        assert!(the_form(&app).background);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Tab);
        typed(&mut app, "Do X");
        press(&mut app, KeyCode::Tab);
        typed(&mut app, "issue_9x");
        press(&mut app, KeyCode::Backspace);
        // Tab from the last field wraps; shift-tab back.
        press(&mut app, KeyCode::Tab);
        assert_eq!(the_form(&app).field, Field::Place);
        press(&mut app, KeyCode::BackTab);
        assert_eq!(the_form(&app).field, Field::Input);
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert!(app.editing.is_some());
        assert_eq!(
            app.edited(Ok(Some("line one\nline two".into()))),
            Some(Request::Start(Start {
                repo: None,
                profile: Some("work".into()),
                harness: Some("claude".into()),
                model: Some("opus".into()),
                background: true,
                title: Some("Do X".into()),
                input: Some("issue_9".into()),
                brief: "line one\nline two".into(),
                from: None,
            }))
        );
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("starting issue_9…"));
        app.reply(Reply::Started(Ok(Done {
            notes: vec!["started issue_9.".into()],
        })));
        assert_eq!(app.message.as_deref(), Some("started issue_9."));
        assert_eq!(app.mode, Mode::List);
    }

    #[test]
    fn nothing_written_or_a_refusal_goes_back_to_the_form_brief_kept() {
        let mut app = form();
        press(&mut app, KeyCode::Enter);
        // Nothing written: back to the form, nothing asked.
        assert_eq!(app.edited(Ok(None)), None);
        assert_eq!(
            app.message.as_deref(),
            Some("no brief written: nothing started")
        );
        assert!(app.editing.is_none());
        // The editor failed: the same.
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.edited(Err("vi exited with 1".into())), None);
        assert_eq!(app.message.as_deref(), Some("vi exited with 1"));
        assert!(matches!(app.mode, Mode::Start { .. }));
        // Refused: the form again, with the brief to edit again.
        press(&mut app, KeyCode::Enter);
        let r = app.edited(Ok(Some("the brief".into())));
        assert!(matches!(r, Some(Request::Start(_))));
        app.reply(Reply::Started(Err(Error(
            "--repo must be one of: api".into(),
        ))));
        assert_eq!(app.message.as_deref(), Some("--repo must be one of: api"));
        assert_eq!(the_form(&app).brief.as_deref(), Some("the brief"));
        // Esc leaves it.
        press(&mut app, KeyCode::Esc);
        assert_eq!((&app.mode, app.quit), (&Mode::List, false));
        // Options that can't be had: back to the list, saying why.
        press(&mut app, KeyCode::Char('n'));
        app.reply(Reply::StartOptions(Err(Error("no config".into()))));
        assert_eq!(app.mode, Mode::List);
        assert_eq!(app.message.as_deref(), Some("no config"));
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
