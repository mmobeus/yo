//! The yo API: its trait and types, shared by the daemon and its clients.
//!
//! Minimal, shaped by what `yo tui` and `yo app` call: a look at the
//! sessions, bringing one's tab to the front, sending one a message,
//! resuming one, tearing one down (or those it started), sweeping
//! worktrees, starting one, the messages between them, and what one was
//! told. Its
//! implementations are `yo-local` (in process, over yo-core) and
//! `yo-client` (over a pipe to a `yo _api`, which serves `yo-local`; the
//! daemon's socket from phase 7). [`Call`] and [`Reply`] are what travels.
//!
//! What changes anything is asked for in two calls where a person should
//! see it first: a preview, then the change, which plans again rather than
//! trusting the preview, so what's refused then is refused still.

use serde::{Deserialize, Serialize};

pub mod approval;

/// The yo API. Nothing above it knows which implementation it has.
pub trait Api: Send {
    /// One look at the sessions, those `filter` keeps, in `yo sessions`'
    /// order. Each look also records live sessions the ledger hasn't, as
    /// `yo sessions` does.
    fn sessions(&mut self, filter: &Filter) -> Result<Listing, Error>;

    /// Brings a running session's tab to the front, by its key.
    fn focus(&mut self, key: &str) -> Result<Done, Error>;

    /// Sends `text` to a session, as `yo NAME --no-focus 'text'` does: typed
    /// into its tab if it's running, the tab left where it is, else it's
    /// resumed with `text` as its next prompt.
    fn send(&mut self, key: &str, text: &str) -> Result<Done, Error>;

    /// Reopens a session that isn't running, as `yo resume NAME` does,
    /// refusing what that refuses.
    fn resume(&mut self, key: &str) -> Result<Done, Error>;

    /// What [`Api::down`] would do, as `yo down NAME --dry-run` (or
    /// `--children`) says it. Planned as `--yes` plans it, since the
    /// person's yes comes before it runs: a session still working, or
    /// uncommitted work, is refused (an error), and children like those are
    /// skipped.
    fn down_preview(&mut self, down: &Down) -> Result<Preview, Error>;

    /// Tears down what [`Api::down_preview`] showed, planned again first.
    fn down(&mut self, down: &Down) -> Result<Done, Error>;

    /// Every repo's worktrees, as `yo sweep` classifies them.
    fn sweep_preview(&mut self) -> Result<Sweep, Error>;

    /// Removes these worktrees (by [`Worktree::path`]), each classified
    /// again first: one that's [`Verdict::Keep`] by now is left.
    fn sweep(&mut self, paths: &[String]) -> Result<Done, Error>;

    /// What a new session can be started with: the config's repos,
    /// profiles and harnesses.
    fn start_options(&mut self) -> Result<StartOptions, Error>;

    /// Starts a session, as `yo --repo=REPO NAME 'brief'` (with the
    /// other flags [`Start`] has) does: planned and refused by the same
    /// code.
    fn start(&mut self, start: &Start) -> Result<Done, Error>;

    /// The messages between sessions that `select` picks, oldest first,
    /// as `yo messages` lists them.
    fn messages(&mut self, select: &MessageFilter) -> Result<Vec<Message>, Error>;

    /// What session `key` was told, oldest first: its brief, its prompts
    /// (typed in its tab or sent to it; Claude's only, whose hook logs
    /// them) and the messages to and from it. Not what it said back: yo
    /// doesn't log a session's replies.
    fn history(&mut self, key: &str) -> Result<History, Error>;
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
    /// Only the sessions started to report back to this one (by name or
    /// id), as `yo sessions --from` lists them.
    #[serde(default)]
    pub from: Option<String>,
}

/// One look at the sessions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// Those the filter keeps, those waiting on a person first.
    pub rows: Vec<Session>,
    /// How many records there are before the filter.
    pub records: usize,
    /// How many of all the records wait on a person (`needs you` or
    /// `waiting?`), before the filter: the app's menu bar count.
    #[serde(default)]
    pub needs_you: usize,
    /// The repos and harnesses among all the records, for choosing a
    /// filter: sorted, each once.
    pub repos: Vec<String>,
    pub harnesses: Vec<String>,
    /// When it was looked at (unix seconds), for saying how long ago.
    pub now: i64,
    /// Whether a session coming to need you is notified
    /// (`defaults.notify`), as yo's hook decides it: the app's
    /// notifications go by it.
    #[serde(default)]
    pub notify: bool,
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
    /// Where it runs (`iterm`, `tmux`, or `bg`: in the background).
    pub runner: String,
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

/// What to tear down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Down {
    /// The session, by its key.
    pub key: String,
    /// The sessions it started, rather than it.
    pub children: bool,
    /// With `children`: only these (by key), those the preview said it
    /// would tear down ([`Preview::keys`]), so one it skipped, or one
    /// started since, isn't torn down unseen. `None`: every one that can be.
    pub only: Option<Vec<String>>,
}

/// What a change would do, in lines for a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub lines: Vec<String>,
    /// Whether there's anything to do: `false` when it would do nothing
    /// (every child skipped, say), and the lines say why.
    pub go: bool,
    /// The sessions it would tear down, by key: for [`Down::only`].
    pub keys: Vec<String>,
}

/// Every repo's worktrees, as `yo sweep` lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sweep {
    /// By repo, then by verdict.
    pub rows: Vec<Worktree>,
    /// What sweep said besides (a repo whose PRs it couldn't list, or
    /// with no clone).
    pub notes: Vec<String>,
}

/// One worktree, as sweep classified it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub repo: String,
    pub path: String,
    /// `None` when detached.
    pub branch: Option<String>,
    pub verdict: Verdict,
    /// Why, as `yo sweep` says it.
    pub why: String,
}

/// What sweep makes of a worktree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// Its work landed: `yo sweep --apply` removes it.
    Dead,
    /// Unmerged work: `--include-stale`.
    Stale,
    /// A session `resume-all` would bring back: `--include-suspended`.
    Suspended,
    /// Never removed.
    Keep,
}

impl Verdict {
    /// As `yo sweep` says it.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Dead => "DEAD",
            Verdict::Stale => "STALE",
            Verdict::Suspended => "SUSP",
            Verdict::Keep => "KEEP",
        }
    }
}

/// What a new session can be started with, from the config.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartOptions {
    /// The repos' keys, in the config's order.
    pub repos: Vec<String>,
    pub profiles: Vec<String>,
    /// The harnesses yo knows, the default first.
    pub harnesses: Vec<String>,
    /// The repo an unnamed session goes to (`defaults.defaultRepo`).
    pub default_repo: Option<String>,
}

/// A session to start: `yo`'s flags and arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    /// `--repo`; with neither it nor `profile`, the repo is inferred as
    /// `yo` infers it, from where the API runs.
    pub repo: Option<String>,
    /// `--profile`.
    pub profile: Option<String>,
    /// `--harness`; `None` is what the config says.
    pub harness: Option<String>,
    /// `--model`.
    pub model: Option<String>,
    /// `--bg`: in the background, through the harness's own background
    /// mode (Claude's), rather than in a tab.
    #[serde(default)]
    pub background: bool,
    /// `--title`.
    pub title: Option<String>,
    /// The session's name, or an issue's or PR's URL; `None` for an
    /// unnamed session.
    pub input: Option<String>,
    /// Its first message. After a URL's own, as `yo URL 'extra'` adds it.
    pub brief: String,
    /// `--from`: the session it reports back to.
    #[serde(default)]
    pub from: Option<String>,
}

/// Which messages to list, as `yo messages` picks them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFilter {
    /// Only those to or from this session (by any name it goes by).
    pub session: Option<String>,
    /// Only those to or from this session or one it started (`--from`).
    pub from: Option<String>,
}

/// One message between sessions, a line of `yo messages`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    /// Unix milliseconds: when it was sent, else when it was received.
    pub ts: i64,
    /// Its sender's name: for a claimed message, the name its text claims.
    /// `None`: sent by a person, from a shell or an app.
    pub from: Option<String>,
    pub to: String,
    /// How it went, as `yo messages` says it: `peer`, `typed`,
    /// `background` or `relay`.
    pub via: String,
    /// What yo knows of its sender and delivery, as `yo messages` says
    /// it: `confirmed`, `claimed`, `sent` or `not sent`.
    pub state: String,
    /// Empty when event text is off.
    pub text: String,
}

/// A session's [`history`](Api::history).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    /// What was said, oldest first.
    pub said: Vec<Said>,
    /// Whether its prompts are listed: only where its harness's hook logs
    /// them (Claude's). Without, only its brief and its messages are.
    pub prompts: bool,
}

/// One thing in a session's [`history`](Api::history).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    /// Unix milliseconds.
    pub ts: i64,
    /// `brief` (the first prompt of a session started with one),
    /// `prompt` (typed in its tab, or sent to it) or `message`.
    pub what: String,
    /// Empty when event text is off.
    pub text: String,
    /// A message's sender, recipient, delivery and state; `None` for a
    /// prompt.
    pub message: Option<Message>,
}

/// One call to the [`Api`], as it travels to an implementation in another
/// process (`yo _api`, through `yo-client`): a line of JSON each way, one
/// call and then its [`Reply`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "camelCase")]
pub enum Call {
    Sessions { filter: Filter },
    Focus { key: String },
    Send { key: String, text: String },
    Resume { key: String },
    DownPreview { down: Down },
    Down { down: Down },
    SweepPreview,
    Sweep { paths: Vec<String> },
    StartOptions,
    Start { start: Start },
    Messages { select: MessageFilter },
    History { key: String },
}

/// What a [`Call`] gave: the method's value, or its error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    Listing(Listing),
    Done(Done),
    Preview(Preview),
    Sweep(Sweep),
    StartOptions(StartOptions),
    Messages(Vec<Message>),
    History(History),
    Error(Error),
}

impl Call {
    /// Makes the call on `api`.
    pub fn on(&self, api: &mut dyn Api) -> Reply {
        fn reply<T>(r: Result<T, Error>, ok: fn(T) -> Reply) -> Reply {
            r.map_or_else(Reply::Error, ok)
        }
        match self {
            Call::Sessions { filter } => reply(api.sessions(filter), Reply::Listing),
            Call::Focus { key } => reply(api.focus(key), Reply::Done),
            Call::Send { key, text } => reply(api.send(key, text), Reply::Done),
            Call::Resume { key } => reply(api.resume(key), Reply::Done),
            Call::DownPreview { down } => reply(api.down_preview(down), Reply::Preview),
            Call::Down { down } => reply(api.down(down), Reply::Done),
            Call::SweepPreview => reply(api.sweep_preview(), Reply::Sweep),
            Call::Sweep { paths } => reply(api.sweep(paths), Reply::Done),
            Call::StartOptions => reply(api.start_options(), Reply::StartOptions),
            Call::Start { start } => reply(api.start(start), Reply::Done),
            Call::Messages { select } => reply(api.messages(select), Reply::Messages),
            Call::History { key } => reply(api.history(key), Reply::History),
        }
    }
}
