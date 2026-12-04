//! A permission prompt yo's hook hands the app, and the app's answer:
//! one line of JSON each way on the app's socket ([`crate::paths::app_socket`]).
//! Not the yo API: no [`crate::Api`] call asks or answers one, so nothing
//! that can call the API (`yo _api`, `yo mcp`) can approve a prompt. See
//! "Approvals" in the design.

use serde::{Deserialize, Serialize};

/// A session waiting on a person to allow a tool: what the hook sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The request's own id, which its answer names.
    pub id: String,
    /// The session's ledger key, as [`crate::Session`]'s `key`.
    pub key: String,
    /// Its yo name, if it has one.
    #[serde(default)]
    pub name: Option<String>,
    pub harness: String,
    /// The tool it wants to run (`Bash`, `Edit`, ...).
    pub tool: String,
    /// The tool's whole input, as the harness gave it (JSON text), so the
    /// person sees what runs, not only the model's description of it.
    pub input: String,
    /// Where the session runs.
    #[serde(default)]
    pub cwd: String,
    /// Whether the harness shows its own prompt too while the hook waits
    /// (Claude does), so the person may answer it there: the app then
    /// withdraws the request once the session's status says it no longer
    /// waits. Codex shows none until the hook returns, so nothing else
    /// answers it, and its status (read from what it writes) can't say.
    #[serde(default)]
    pub shown_elsewhere: bool,
}

/// The app's answer: allow or deny, once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The [`Ask`]'s id.
    pub id: String,
    pub allow: bool,
}
