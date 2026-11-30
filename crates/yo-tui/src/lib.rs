//! `yo tui`: the interactive view of yo's sessions, over the yo API.
//!
//! The API runs on a thread of its own (a look can take a second, when it
//! asks gh for PRs), so keys never wait for it: the screen is redrawn from
//! what the latest look said.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};
use yo_proto::{Api, Filter};

mod app;
mod editor;
mod view;

use app::{App, Reply, Request};

/// How often it looks again, as `yo sessions --watch` does.
const EVERY: Duration = Duration::from_secs(2);

/// How long a frame waits for a key before checking for a reply.
const TICK: Duration = Duration::from_millis(100);

/// Runs `yo tui` in this terminal until `q`.
pub fn run(api: Box<dyn Api>) -> io::Result<()> {
    let (ask, asked) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    // Not joined: once the TUI is done, its next send fails and it returns.
    thread::spawn(move || serve(api, &asked, &answer, EVERY));
    let _ = ask.send(Request::Look(Filter::default()));
    let mut terminal = ratatui::try_init()?;
    let res = frames(&mut terminal, &ask, &answers);
    ratatui::restore();
    res
}

fn frames(
    terminal: &mut ratatui::DefaultTerminal,
    ask: &Sender<Request>,
    answers: &Receiver<Reply>,
) -> io::Result<()> {
    let mut app = App::default();
    while !app.quit {
        while let Ok(r) = answers.try_recv() {
            app.reply(r);
        }
        if app.editing.is_some() {
            let brief = suspended(terminal, || editor::edit(&editor::command(), &seed(&app)))?;
            if let Some(r) = app.edited(brief) {
                let _ = ask.send(r);
            }
        }
        terminal.draw(|f| view::draw(f, &app))?;
        if event::poll(TICK)?
            && let Event::Key(k) = event::read()?
            && k.kind == KeyEventKind::Press
            && let Some(r) = app.key(k)
        {
            let _ = ask.send(r);
        }
    }
    Ok(())
}

/// The brief the editor opens with: one kept from a start that failed.
fn seed(app: &App) -> String {
    app.editing
        .as_ref()
        .and_then(|(_, f)| f.brief.clone())
        .map(|b| b + "\n")
        .unwrap_or_default()
}

/// Runs `f` with the terminal given back as it was (out of raw mode and the
/// alternate screen), then takes it again and redraws from scratch, at its
/// size now (the editor's window may have been resized).
fn suspended<T>(term: &mut ratatui::DefaultTerminal, f: impl FnOnce() -> T) -> io::Result<T> {
    use ratatui::crossterm::{execute, terminal};
    ratatui::restore();
    let out = f();
    terminal::enable_raw_mode()?;
    execute!(io::stdout(), terminal::EnterAlternateScreen)?;
    // Not `clear`, which asks the terminal where its cursor is: resizing
    // clears it all, and redraws everything, without asking.
    let size = term.size()?;
    term.resize(size.into())?;
    Ok(out)
}

/// The API's thread: a look every `every`, and one after each request,
/// until the TUI hangs up.
fn serve(
    mut api: Box<dyn Api>,
    asked: &Receiver<Request>,
    answer: &Sender<Reply>,
    every: Duration,
) {
    let mut filter = Filter::default();
    loop {
        let reply = match asked.recv_timeout(every) {
            Ok(Request::Look(f)) => {
                filter = f;
                None
            }
            Ok(Request::Focus(key)) => Some(Reply::Done(api.focus(&key))),
            Ok(Request::Send(key, text)) => Some(Reply::Done(api.send(&key, &text))),
            Ok(Request::Resume(key)) => Some(Reply::Done(api.resume(&key))),
            Ok(Request::DownPreview(d)) => {
                let p = api.down_preview(&d);
                Some(Reply::DownPreview(d, p))
            }
            Ok(Request::Down(d)) => Some(Reply::Done(api.down(&d))),
            Ok(Request::SweepPreview) => Some(Reply::SweepPreview(api.sweep_preview())),
            Ok(Request::Sweep(paths)) => Some(Reply::Done(api.sweep(&paths))),
            Ok(Request::StartOptions) => Some(Reply::StartOptions(api.start_options())),
            Ok(Request::Start(s)) => Some(Reply::Started(api.start(&s))),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Some(r) = reply
            && answer.send(r).is_err()
        {
            return;
        }
        if answer.send(Reply::Listing(api.sessions(&filter))).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
