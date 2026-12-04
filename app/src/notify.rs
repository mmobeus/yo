//! The app's own notifications: one when a session comes to need you, and
//! a click on one brings that session's tab to the front. yo's hook leaves
//! notifying to the app while it listens on its socket (listen.rs).

use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;

/// Shows a notification, `title` and `body`; a click on it focuses session
/// `key` (see [`on_click`]).
pub fn send(app: &AppHandle, title: &str, body: &str, key: &str) {
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .extra("key", key)
        .show();
}

/// Shows a notification, `title` and `body`, for something to answer in
/// the window (an approval): a click on it shows the window.
pub fn send_to_window(app: &AppHandle, title: &str, body: &str) {
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(body)
        .extra("window", true)
        .show();
}

/// From now on, a click on one of the app's notifications focuses its
/// session; one that can't be focused (it's stopped since) shows the
/// window instead, with why. One for the window shows the window.
pub fn on_click(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |done| {
        if done.action_id() != "tap" {
            return;
        }
        let window = done
            .notification()
            .and_then(|n| n.extra().get("window"))
            .is_some();
        if window {
            crate::show(&handle);
            return;
        }
        let key = done
            .notification()
            .and_then(|n| n.extra().get("key"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let Some(key) = key else {
            return;
        };
        let app = handle.clone();
        tauri::async_runtime::spawn(async move {
            let focused = crate::actions::on_api(&app, move |api| api.focus(&key)).await;
            if let Err(why) = focused {
                crate::show(&app);
                let _ = app.emit_to("main", "said", why);
            }
        });
    });
}
