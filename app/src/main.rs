//! yo app: the Tauri shell. Talks to yo through yo-client; holds no yo logic.
//!
//! A menu bar app (no Dock icon): its title is how many sessions need you,
//! a click shows the window (the session list, a detail pane, and focus),
//! and its menu quits. The window acts on a session too (send, resume, down,
//! start) and lists the messages between them (actions.rs), and answers
//! the permission prompts yo's hook hands it (approvals.rs). The yo API is
//! in a `yo _api` it starts; the UI can call only the commands in
//! commands.rs (capabilities/main.json). While it runs it listens on its
//! socket (listen.rs) for those prompts, and sends the needs-you
//! notifications yo's hook sends otherwise (notify.rs).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use yo_client::Client;
use yo_proto::Done;

mod actions;
mod approvals;
mod listen;
mod notify;
mod worker;

#[cfg(test)]
mod tests;

use worker::{Look, Worker};

/// How often it looks at the sessions, as `yo tui` does.
const EVERY: Duration = Duration::from_secs(2);

/// The latest look, for a window that's just opened.
#[derive(Default)]
pub(crate) struct Latest(pub(crate) Mutex<Look>);

/// The thread with the API.
pub(crate) struct Link(Worker);

/// The latest look at the sessions.
#[tauri::command]
fn look(latest: tauri::State<'_, Latest>) -> Look {
    latest.0.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Brings session `key`'s tab to the front, and puts the window away.
#[tauri::command]
async fn focus(app: AppHandle, key: String) -> Result<Done, String> {
    let done = actions::on_api(&app, move |api| api.focus(&key)).await?;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    Ok(done)
}

/// Shows the window, or puts it away if it's showing.
fn toggle(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
    } else {
        show(app);
    }
}

pub(crate) fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    let exe = std::env::current_exe().ok();
    let yo = worker::yo_beside(exe.as_deref());
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .manage(Latest::default())
        .manage(Arc::new(approvals::Desk::default()))
        .invoke_handler(tauri::generate_handler![
            look,
            focus,
            actions::send,
            actions::resume,
            actions::preview,
            actions::down,
            actions::options,
            actions::start,
            actions::messages,
            actions::history,
            approvals::approvals,
            approvals::answer
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let quit = MenuItem::with_id(app, "quit", "Quit yo", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&quit])?;
            let tray = TrayIconBuilder::with_id("yo")
                .title("yo")
                .tooltip("yo: sessions")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if event.id() == "quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle(tray.app_handle());
                    }
                })
                .build(app)?;
            // The app notifies only while it holds its socket, which is
            // when yo's hook leaves it to: otherwise there'd be two, or none.
            let holds = match listen::socket().map(|s| listen::bind(&s)) {
                Some(Ok(listener)) => {
                    approvals::serve(app.handle().clone(), listener);
                    notify::on_click(app.handle());
                    true
                }
                _ => false,
            };
            let handle = app.handle().clone();
            let api = Box::new(Client::spawn(yo.clone()));
            let mut seen: Option<yo_proto::Listing> = None;
            let worker = Worker::start(api, EVERY, move |look| {
                if let Some(listing) = &look.listing {
                    let desk = handle.state::<Arc<approvals::Desk>>();
                    for n in worker::notes(seen.as_ref(), listing, holds) {
                        // One waiting on an approval was notified of that,
                        // when it came.
                        if !desk.holds(&n.key) {
                            notify::send(&handle, &n.title, &n.body, &n.key);
                        }
                    }
                    seen = Some(listing.clone());
                }
                let _ = tray.set_title(Some(look.title()));
                if handle
                    .state::<Arc<approvals::Desk>>()
                    .looked(&look, Instant::now())
                {
                    approvals::changed(&handle);
                }
                let _ = handle.emit_to("main", "look", &look);
                if let Ok(mut latest) = handle.state::<Latest>().0.lock() {
                    *latest = look;
                }
            });
            app.manage(Link(worker));
            Ok(())
        })
        .on_window_event(|w, event| {
            // Closing the window puts it away; the menu quits.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("yo app: can't start");
    app.run(|app, event| {
        // `yo app` (or opening the bundle) while it runs shows the window.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
