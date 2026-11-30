//! The yo API: its trait and types, shared by the daemon and its clients.
//!
//! Minimal, shaped by what `yo tui` calls: a look at the sessions, and
//! bringing one's tab to the front. Its implementations are `yo-local` (in
//! process, over yo-core) and, once the daemon exists, `yo-client`.

use serde::{Deserialize, Serialize};

/// The yo API. Nothing above it knows which implementation it has.
pub trait Api: Send {
    /// One look at the sessions, those `filter` keeps, in `yo sessions`'
    /// order. Each look also records live sessions the ledger hasn't, as
    /// `yo sessions` does.
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error>;

    /// Brings a running session's tab to the front, by its key.
    fn focus(&mut self, key: &str) -> Result<Done, Error>;
}

/// What went wrong, in words for a person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Which sessions to list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// Only those waiting on a person.
    pub needs_me: bool,
    pub repo: Option<String>,
    pub harness: Option<String>,
}

/// One look at the sessions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// Those the filter keeps, those waiting on a person first.
    pub rows: Vec<Session>,
    /// How many records there are before the filter.
    pub records: usize,
    /// The repos and harnesses among all the records, for choosing a
    /// filter: sorted, each once.
    pub repos: Vec<String>,
    pub harnesses: Vec<String>,
    /// When it was looked at (unix seconds), for saying how long ago.
    pub now: i64,
}

/// A session's state, as `yo sessions` lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Running, and blocked until someone answers it.
    NeedsYou,
    /// No id a while after launch: likely stopped at a prompt.
    #[serde(rename = "waiting?")]
    Stuck,
    Idle,
    Working,
    /// Running; its harness doesn't say what it's doing.
    Running,
    Ready,
    Ended,
    Gone,
    NoId,
}

/// One session: a row of `yo sessions`, with what the detail pane shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// What [`Api::focus`] takes.
    pub key: String,
    pub state: State,
    /// The state as `yo sessions` says it (`needs you: permission`,
    /// `idle (no tab)`).
    pub state_words: String,
    /// When it entered this state (unix seconds), where that's known.
    pub since: Option<i64>,
    pub name: Option<String>,
    pub title: Option<String>,
    pub brief: Option<String>,
    pub repo: Option<String>,
    pub profile: Option<String>,
    pub harness: String,
    pub branch: Option<String>,
    pub pr: Option<Pr>,
    pub last_prompt: Option<String>,
    pub last_tool: Option<String>,
    pub last_tool_summary: Option<String>,
    /// Its latest activity (unix seconds).
    pub last_activity: Option<i64>,
    /// Spent so far (US dollars, the harness's estimate).
    pub cost_usd: Option<f64>,
    /// How full its context is.
    pub context_pct: Option<f32>,
    pub worktree: String,
    /// The session it reports back to.
    pub started_by: Option<String>,
}

/// A branch's PR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    pub number: u64,
    /// `open`, `merged` or `closed`.
    pub state: String,
}

/// What a request did, in lines for a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    pub notes: Vec<String>,
}
