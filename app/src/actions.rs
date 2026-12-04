//! The window's actions on a session, each one call on the yo API (through
//! the worker's thread), passed through as it is: send, resume, down (its
//! preview, then the change), start (its options, then the start), and the
//! messages between sessions, and what a session was told. What's refused is refused by yo, in yo's
//! words; nothing here decides.

use tauri::{AppHandle, Manager};
use yo_proto::{
    Api, Done, Down, Error, History, Message, MessageFilter, Preview, Start, StartOptions,
};

use crate::Link;

/// Makes `f`'s call on the worker's thread, off the main one, and what it
/// gave, its error in words.
pub async fn on_api<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&mut dyn Api) -> Result<T, Error> + Send + 'static,
) -> Result<T, String> {
    let app = app.clone();
    let call = tauri::async_runtime::spawn_blocking(move || app.state::<Link>().0.call(f));
    let r = call.await.map_err(|e| e.to_string())?;
    r.and_then(|r| r).map_err(|e| e.0)
}

/// Sends `text` to session `key`, as `yo NAME --no-focus 'text'` does.
#[tauri::command]
pub async fn send(app: AppHandle, key: String, text: String) -> Result<Done, String> {
    on_api(&app, move |api| api.send(&key, &text)).await
}

/// Reopens session `key`, as `yo resume NAME` does.
#[tauri::command]
pub async fn resume(app: AppHandle, key: String) -> Result<Done, String> {
    on_api(&app, move |api| api.resume(&key)).await
}

/// What tearing `down` down would do, as `yo down NAME --dry-run` says it.
#[tauri::command]
pub async fn preview(app: AppHandle, down: Down) -> Result<Preview, String> {
    on_api(&app, move |api| api.down_preview(&down)).await
}

/// Tears down what the preview showed, planned again first.
#[tauri::command]
pub async fn down(app: AppHandle, down: Down) -> Result<Done, String> {
    on_api(&app, move |api| api.down(&down)).await
}

/// What a new session can be started with.
#[tauri::command]
pub async fn options(app: AppHandle) -> Result<StartOptions, String> {
    on_api(&app, |api| api.start_options()).await
}

/// Starts a session, as `yo --repo=REPO NAME 'brief'` does.
#[tauri::command]
pub async fn start(app: AppHandle, start: Start) -> Result<Done, String> {
    on_api(&app, move |api| api.start(&start)).await
}

/// The messages between sessions, as `yo messages` lists them.
#[tauri::command]
pub async fn messages(app: AppHandle, select: MessageFilter) -> Result<Vec<Message>, String> {
    on_api(&app, move |api| api.messages(&select)).await
}

/// What session `key` was told: its brief, its prompts and its messages.
#[tauri::command]
pub async fn history(app: AppHandle, key: String) -> Result<History, String> {
    on_api(&app, move |api| api.history(&key)).await
}
