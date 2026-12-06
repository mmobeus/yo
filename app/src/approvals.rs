//! Approvals: the permission prompts yo's hook hands the app on its socket,
//! held until the person answers one here, or it's withdrawn (see
//! "Approvals" in the design). The answer is allow or deny, once.
//!
//! The [`Desk`] holds them, with nothing Tauri in it; the commands and the
//! listener's thread are the Tauri side. An answer travels only on the
//! connection the hook opened: no API call or other command can give one.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use yo_proto::State;
use yo_proto::approval::{Answer, Ask};

use crate::worker::{Look, Note};

#[cfg(test)]
mod tests;

/// The longest request taken: a tool's whole input (a file it writes) can
/// be large, but not without end.
const MOST: u64 = 16 << 20;

/// How long a request has to arrive once its hook connects.
const ARRIVING: Duration = Duration::from_secs(5);

/// How long after a request arrives a look may withdraw it: the session's
/// status says it waits (Claude's own state, or the needs-you yo's hook
/// logged before asking) by then.
pub const GRACE: Duration = Duration::from_secs(5);

/// The longest a request is held: the hook stops waiting before this
/// (yo-core's `approvals::WAIT`, 570 seconds).
pub const HELD: Duration = Duration::from_secs(600);

struct Pending {
    ask: Ask,
    conn: UnixStream,
    at: Instant,
}

/// The requests waiting for an answer, oldest first.
#[derive(Default)]
pub struct Desk(Mutex<Vec<Pending>>);

impl Desk {
    /// Reads the request on `conn`, a hook's, and holds it. The request.
    pub fn take(&self, conn: UnixStream, at: Instant) -> io::Result<Ask> {
        conn.set_read_timeout(Some(ARRIVING))?;
        let mut line = String::new();
        BufReader::new((&conn).take(MOST)).read_line(&mut line)?;
        let ask: Ask = serde_json::from_str(line.trim_end())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        conn.set_nonblocking(true)?;
        let mut held = self.lock();
        // One request per id: a second is refused, by closing it.
        if held.iter().any(|p| p.ask.id == ask.id) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "asked already",
            ));
        }
        held.push(Pending {
            ask: ask.clone(),
            conn,
            at,
        });
        Ok(ask)
    }

    /// Whether a request from session `key` waits: its own notification
    /// says so already.
    pub fn holds(&self, key: &str) -> bool {
        self.lock().iter().any(|p| p.ask.key == key)
    }

    /// The needs-you notifications in `notes` to show: not one for a
    /// session with a request held, which was notified of that when it
    /// came.
    pub fn unheld(&self, notes: Vec<Note>) -> Vec<Note> {
        notes.into_iter().filter(|n| !self.holds(&n.key)).collect()
    }

    /// The requests waiting, oldest first.
    pub fn list(&self) -> Vec<Ask> {
        self.lock().iter().map(|p| p.ask.clone()).collect()
    }

    /// Answers request `id`: its hook gets the answer, and it's gone from
    /// here.
    pub fn answer(&self, id: &str, allow: bool) -> Result<(), String> {
        let mut held = self.lock();
        let i = held
            .iter()
            .position(|p| p.ask.id == id)
            .ok_or("that request isn't waiting any more")?;
        let p = held.remove(i);
        let mut line = serde_json::to_vec(&Answer {
            id: id.to_string(),
            allow,
        })
        .map_err(|e| e.to_string())?;
        line.push(b'\n');
        let _ = p.conn.set_nonblocking(false);
        let _ = p.conn.set_write_timeout(Some(ARRIVING));
        (&p.conn)
            .write_all(&line)
            .map_err(|e| format!("the session stopped waiting ({e})"))
    }

    /// Withdraws what no longer waits, after a look at `now`: a request
    /// whose hook has gone (it gave up, or its session ended), one whose
    /// session the look (once [`GRACE`] has passed) doesn't list, one
    /// whose harness shows its prompt elsewhere too and whose session the
    /// look doesn't show needing you (answered in the terminal), and one
    /// held past [`HELD`]. Closing its connection ends its hook. Whether
    /// any went.
    pub fn looked(&self, look: &Look, now: Instant) -> bool {
        let mut held = self.lock();
        let before = held.len();
        held.retain(|p| {
            let age = now.saturating_duration_since(p.at);
            let waits = match &look.listing {
                Some(l) if age >= GRACE => l.rows.iter().any(|s| {
                    s.key == p.ask.key
                        && (!p.ask.shown_elsewhere
                            || matches!(s.state, State::NeedsYou | State::Stuck))
                }),
                // Without a listing, or too soon, it can't say.
                _ => true,
            };
            waits && age < HELD && hook_waits(&p.conn)
        });
        held.len() != before
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Pending>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Whether the hook at the other end of `conn` still waits: it sends
/// nothing after its request, so anything to read (its end, or more) says
/// it doesn't.
fn hook_waits(conn: &UnixStream) -> bool {
    let mut b = [0u8; 1];
    matches!((&*conn).read(&mut b), Err(e) if e.kind() == io::ErrorKind::WouldBlock)
}

/// The notification for request `ask`, its title and body, as yo's
/// `notify` setting says, which `latest`, the last look, carries: none
/// when it's off, and one before the first look.
pub fn ask_note(ask: &Ask, latest: &Look) -> Option<(String, String)> {
    if !latest.listing.as_ref().is_none_or(|l| l.notify) {
        return None;
    }
    let who = ask.name.as_deref().unwrap_or(&ask.key);
    Some((
        format!("yo: {who} asks to use {}", ask.tool),
        "Allow or deny it in yo's window.".into(),
    ))
}

/// Listens on `listener` (the app's socket, from `listen::bind`) for the
/// hook's requests, on a thread of its own:
/// each one is held on the [`Desk`], and the window told.
pub fn serve(app: AppHandle, listener: UnixListener) {
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let app = app.clone();
            // Each on its own thread, so one slow to send its request
            // keeps no other waiting.
            std::thread::spawn(move || {
                let desk = app.state::<Arc<Desk>>();
                if let Ok(ask) = desk.take(conn, Instant::now()) {
                    changed(&app);
                    let note = app
                        .state::<crate::Latest>()
                        .0
                        .lock()
                        .map(|latest| ask_note(&ask, &latest))
                        .unwrap_or_else(|_| ask_note(&ask, &Look::default()));
                    if let Some((title, body)) = note {
                        crate::notify::send_to_window(&app, &title, &body);
                    }
                }
            });
        }
    });
}

/// Tells the window what's waiting.
pub fn changed(app: &AppHandle) {
    let desk = app.state::<Arc<Desk>>();
    let _ = app.emit_to("main", "approvals", desk.list());
}

/// The requests waiting, for a window that's just opened.
#[tauri::command]
pub fn approvals(desk: tauri::State<'_, Arc<Desk>>) -> Vec<Ask> {
    desk.list()
}

/// Allows or denies request `id`, once.
#[tauri::command]
pub fn answer(app: AppHandle, id: String, allow: bool) -> Result<(), String> {
    let r = app.state::<Arc<Desk>>().answer(&id, allow);
    changed(&app);
    r
}
