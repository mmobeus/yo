//! What the read-only commands print, from the core's data.

use std::fmt::Write as _;

use yo_core::Ctx;
use yo_core::events::clean;
use yo_core::harness::LiveSession;
use yo_core::ledger::Entry;
use yo_core::messages::{Message, State};
use yo_core::plan::{Action, BranchSpec, Note, Plan, Report};
use yo_core::registry::Mode;
use yo_core::runner::Shown;
use yo_core::runner::{LaunchSpec, Launched};
use yo_core::status::{Filter, Listing, SessionStatus, Status, Want, statuses};

use crate::cli::{Column, Messages as MessagesArgs, Output, Sessions};

/// `yo help`: the guide, then what yo can see.
pub fn help(ctx: &Ctx) -> String {
    let mut s = include_str!("guide.txt").to_string();
    s.push_str(&registry(ctx));
    s
}

/// The repos, profiles and agents, as `yo help` and `yo config show` end.
pub fn registry(ctx: &Ctx) -> String {
    let reg = &ctx.registry;
    let mut s = String::from("configured repos:\n");
    match &reg.config {
        Some(p) => {
            let _ = writeln!(s, "  (from {})", p.display());
        }
        None => {
            s.push_str("  (no config file — single-repo mode, inferred from the current clone)\n")
        }
    }
    let default = reg.default_repo().map(|r| r.key.clone());
    for r in reg.repos() {
        let mut base = reg.base_ref(&*ctx.sys, r);
        if reg.mode(None, Some(r), None) == Mode::Here {
            base.push_str(", in place");
        }
        if let Some(p) = &r.profile {
            let _ = write!(base, ", profile: {p}");
        }
        let mark = if default.as_ref() == Some(&r.key) {
            "*"
        } else {
            " "
        };
        let _ = writeln!(
            s,
            "  {mark} {:<12} {} (base: {base})",
            r.key,
            r.path.display()
        );
    }
    s.push_str("  (* = default)\n");
    if !reg.profiles().is_empty() {
        s.push_str("profiles:\n");
        for p in reg.profiles() {
            let mut d = String::new();
            if let Some(dir) = &p.dir {
                let _ = write!(d, "{}  ", dir.display());
            }
            if !p.owners.is_empty() {
                let _ = write!(d, "owners: {}  ", p.owners.join(" "));
            }
            let repos: Vec<&str> = reg
                .repos_of_profile(&p.name)
                .map(|r| r.key.as_str())
                .collect();
            let repos = if repos.is_empty() {
                "(none)".to_string()
            } else {
                repos.join(" ")
            };
            let _ = writeln!(s, "    {:<12} {d}repos: {repos}", p.name);
        }
    }
    if !reg.agents().is_empty() {
        s.push_str("agents:\n");
        for a in reg.agents() {
            let _ = writeln!(s, "    {:<12} repo: {}", a.name, a.repo);
        }
    }
    s
}

/// `yo config show`.
pub fn config_show(ctx: &Ctx) -> String {
    let path = &ctx.paths.config;
    let mut s = if path.is_file() {
        format!("config: {}\n", path.display())
    } else {
        format!("config: none yet ({})\n", path.display())
    };
    s.push_str(&registry(ctx));
    s
}

/// The columns `yo sessions` shows for `args`.
fn columns(args: &Sessions) -> &[Column] {
    match args.output {
        _ if !args.columns.is_empty() => &args.columns,
        Some(Output::Wide) => WIDE,
        _ if args.watch => WATCH,
        _ => DEFAULT,
    }
}

/// What `yo sessions` asks the core for, given `args`: git only when a
/// branch is shown, the event log only when something from it is.
pub fn want(args: &Sessions) -> Want {
    let json = args.output == Some(Output::Json);
    let columns = columns(args);
    let focus = [
        Column::Activity,
        Column::Cost,
        Column::Context,
        Column::Tool,
        Column::Prompt,
    ];
    Want {
        from: args.from.clone(),
        filter: Filter {
            needs_me: args.needs_me,
            repo: args.repo.clone(),
            harness: args.harness.clone(),
        },
        branches: json || columns.contains(&Column::Branch),
        focus: json || columns.iter().any(|c| focus.contains(c)),
        prs: false,
    }
}

/// `yo sessions`: one row per record, those needing you first, then what
/// the states shown mean. Or every field, as JSON.
pub fn sessions(ctx: &Ctx, listing: &Listing, args: &Sessions) -> serde_json::Result<String> {
    let rows = &listing.rows;
    if args.output == Some(Output::Json) {
        return Ok(serde_json::to_string_pretty(rows)? + "\n");
    }
    if listing.records == 0 {
        return Ok(format!(
            "no sessions in the ledger ({})\n",
            ctx.ledger().dir().display()
        ));
    }
    if rows.is_empty() {
        return Ok(if args.needs_me {
            "no sessions need you\n".to_string()
        } else {
            "no sessions match\n".to_string()
        });
    }
    let mut s = table(rows, columns(args), ctx.sys.unix_now());
    // Asked for by column, or redrawn: just the table.
    if args.columns.is_empty() && !args.watch {
        legend(&mut s, rows);
    }
    Ok(s)
}

/// Clears the screen, cursor at the top.
pub const CLEAR: &str = "\x1b[H\x1b[2J";

/// One redraw of `--watch`: over the last one from the top, each line
/// clearing what it doesn't cover, cut at the terminal's edge rather than
/// wrapped, and no more lines than `rows` holds.
pub fn frame(text: &str, rows: Option<usize>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    // The last row is the cursor's.
    if let Some(fit) = rows.map(|r| r.saturating_sub(1).max(2))
        && lines.len() > fit
    {
        let more = lines.len() - (fit - 1);
        lines.truncate(fit - 1);
        lines.push(format!("… {more} more lines"));
    }
    let mut s = String::from("\x1b[H\x1b[?7l");
    for line in lines {
        let _ = writeln!(s, "{line}\x1b[K");
    }
    s.push_str("\x1b[J\x1b[?7h");
    s
}

/// The rows of an ambiguous name, with the session ids that tell them apart.
pub fn matches(ctx: &Ctx, entries: &[Entry], live: &[LiveSession], shown: &Shown) -> String {
    let rows = statuses(ctx, entries, live, shown);
    let columns = [
        Column::State,
        Column::Name,
        Column::Repo,
        Column::SessionId,
        Column::Title,
    ];
    table(&rows, &columns, ctx.sys.unix_now())
}

const DEFAULT: &[Column] = &[
    Column::State,
    Column::Name,
    Column::Repo,
    Column::Harness,
    Column::Since,
    Column::Title,
];

/// `--watch`'s: what it's doing and has used, the long ones last.
const WATCH: &[Column] = &[
    Column::State,
    Column::Name,
    Column::Repo,
    Column::Harness,
    Column::Since,
    Column::Cost,
    Column::Context,
    Column::Tool,
    Column::Title,
];

const WIDE: &[Column] = &[
    Column::State,
    Column::Name,
    Column::Repo,
    Column::Harness,
    Column::Runner,
    Column::Since,
    Column::Title,
    Column::Pid,
    Column::SessionId,
    Column::Codename,
    Column::Agent,
    Column::Branch,
    Column::StartedBy,
    Column::Created,
    Column::Activity,
    Column::Cost,
    Column::Context,
    Column::Tool,
    Column::Prompt,
];

/// The widest a tool or prompt cell gets; `-o json` has all that's kept.
const CELL: usize = 50;

/// A header and a line per row, each column as wide as its longest cell.
fn table(rows: &[SessionStatus], columns: &[Column], now: i64) -> String {
    let mut lines: Vec<Vec<String>> = vec![columns.iter().map(|c| header(*c)).collect()];
    lines.extend(
        rows.iter()
            .map(|r| columns.iter().map(|c| cell(r, *c, now)).collect()),
    );
    grid(&lines)
}

/// `lines` (a header first), each column as wide as its longest cell.
fn grid(lines: &[Vec<String>]) -> String {
    let n = lines.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..n)
        .map(|i| {
            lines
                .iter()
                .map(|l| l[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut s = String::new();
    for line in lines {
        let mut row = String::new();
        for (text, width) in line.iter().zip(&widths) {
            let _ = write!(row, "{text:<width$}  ");
        }
        s.push_str(row.trim_end());
        s.push('\n');
    }
    s
}

fn header(c: Column) -> String {
    match c {
        Column::State => "STATE",
        Column::Name => "NAME",
        Column::Repo => "REPO",
        Column::Harness => "HARNESS",
        Column::Runner => "RUNNER",
        Column::Since => "SINCE",
        Column::Title => "TITLE",
        Column::Pid => "PID",
        Column::SessionId => "SESSION-ID",
        Column::Codename => "CODENAME",
        Column::Agent => "AGENT",
        Column::Branch => "BRANCH",
        Column::StartedBy => "STARTED-BY",
        Column::Created => "CREATED",
        Column::Activity => "ACTIVITY",
        Column::Cost => "COST",
        Column::Context => "CONTEXT",
        Column::Tool => "TOOL",
        Column::Prompt => "PROMPT",
    }
    .to_string()
}

fn cell(s: &SessionStatus, c: Column, now: i64) -> String {
    let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    let ago = |t: Option<i64>| t.map_or_else(|| "-".into(), |t| age(now - t));
    match c {
        Column::State => s.state_words(),
        Column::Name => dash(&s.name),
        Column::Repo => match (&s.repo, &s.profile) {
            (Some(r), _) => r.clone(),
            (None, Some(p)) => format!("({p})"),
            (None, None) => "-".into(),
        },
        Column::Runner => s.runner_label(),
        Column::Harness => s.harness.clone(),
        Column::Since => ago(s.since),
        Column::Title => dash(&s.title),
        Column::Pid => s.pid.map_or_else(|| "-".into(), |p| p.to_string()),
        Column::SessionId => dash(&s.session_id),
        Column::Codename => dash(&s.codename),
        Column::Agent => dash(&s.agent),
        Column::Branch => dash(&s.branch),
        Column::StartedBy => dash(&s.started_by),
        Column::Created => ago(s.created_at),
        Column::Activity => ago(s.last_activity),
        Column::Cost => s
            .cost_usd
            .map_or_else(|| "-".into(), |c| format!("${c:.2}")),
        Column::Context => s
            .context_pct
            .map_or_else(|| "-".into(), |p| format!("{p:.0}%")),
        Column::Tool => match (&s.last_tool, &s.last_tool_summary) {
            (Some(tool), Some(about)) => clean(&format!("{tool}: {about}"), CELL),
            (tool, _) => dash(tool),
        },
        Column::Prompt => s
            .last_prompt
            .as_deref()
            .map_or_else(|| "-".into(), |p| clean(p, CELL)),
    }
}

/// `yo messages`: a line per message, oldest first, then what its sender
/// check means. Or every field, as JSON. `last`: only that many of the
/// newest (what fits a `--watch` redraw), with no legend.
pub fn messages(
    list: &[Message],
    sel: &MessagesArgs,
    now: i64,
    last: Option<usize>,
) -> serde_json::Result<String> {
    if sel.output.is_some() {
        return Ok(serde_json::to_string_pretty(list)? + "\n");
    }
    if list.is_empty() {
        return Ok(if sel.session.is_some() || sel.from.is_some() {
            "no messages match\n".to_string()
        } else {
            "no messages in the event log\n".to_string()
        });
    }
    let shown = &list[last.map_or(0, |n| list.len().saturating_sub(n))..];
    let mut lines = vec![
        ["WHEN", "FROM", "TO", "VIA", "STATE", "TEXT"]
            .map(str::to_string)
            .to_vec(),
    ];
    for m in shown {
        // The core has cleaned each name for printing.
        let from = m.from.clone().unwrap_or_else(|| "you".to_string());
        let text = if m.text.is_empty() {
            "-".to_string()
        } else {
            clean(&m.text, CELL)
        };
        lines.push(vec![
            age(now - m.ts.div_euclid(1000)),
            from,
            m.to.clone(),
            m.via.name().to_string(),
            m.state.name().to_string(),
            text,
        ]);
    }
    let mut s = grid(&lines);
    if last.is_none() {
        let any = |st: State| list.iter().any(|m| m.state == st);
        if any(State::Claimed) || any(State::Confirmed) {
            s.push_str(
                "\nclaimed = only the message says who sent it; confirmed = its sender logged sending it too\n",
            );
        }
    }
    Ok(s)
}

/// How long ago, in its largest whole unit.
fn age(secs: i64) -> String {
    match secs.max(0) {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// What the states in `rows` mean, under the table.
fn legend(s: &mut String, rows: &[SessionStatus]) {
    let any = |states: &[Status]| rows.iter().any(|r| states.contains(&r.state));
    let mut l = String::new();
    if any(&[Status::NeedsYou, Status::Idle]) {
        l.push_str(
            "needs you = blocked until you answer it in its tab; idle = done with its turn\n",
        );
    }
    if any(&[Status::Ready, Status::Ended, Status::Gone]) {
        l.push_str(
            "ready = resumable (yo resume <name|id>, or yo resume-all); ended = quit with /exit\n\
             (yo resume <name> still reopens it; resume-all skips it); gone = directory removed\n",
        );
    }
    if any(&[Status::Stuck]) {
        l.push_str(
            "waiting? = no session id yet, a while after launch: Codex records a session once its first\n\
             message goes in, so its tab is likely stopped at a prompt (trust, hook review, login);\n\
             yo learns an agy session's only while it runs, so it may have quit\n",
        );
    }
    if let Some(how) = rows.iter().find_map(|r| r.daemon_note.as_deref()) {
        let _ = writeln!(
            l,
            "(daemon) = in a background server shared with other sessions, which yo leaves alone:\n{how}"
        );
    }
    if rows
        .iter()
        .any(|r| r.background.is_some() && r.pid.is_some())
    {
        l.push_str(
            "(background) = run by its harness with no tab of its own (yo --bg): yo <name> takes it over in a tab\n",
        );
    }
    if rows.iter().any(|r| r.no_tab) {
        // How each runner of those comes to leave one running.
        let mut why: Vec<&str> = Vec::new();
        for r in rows.iter().filter(|r| r.no_tab) {
            if let Some(w) = r.runner.unwrap_or_default().tabless_why()
                && !why.contains(&w)
            {
                why.push(w);
            }
        }
        let why: String = why.iter().map(|w| format!(" ({w})")).collect();
        let _ = write!(
            l,
            "(no tab) = still running, but its tab was closed{why}; end it with kill -HUP <pid> (yo sessions -o wide shows\n\
             it), then yo resume <name>\n",
        );
    }
    if !l.is_empty() {
        s.push('\n');
        s.push_str(&l);
    }
}

/// A plan, for `--dry-run`: what was found, then each step.
pub fn dry_run(plan: &Plan) -> String {
    let mut s = String::new();
    for n in &plan.notes {
        note(&mut s, n);
    }
    s.push_str("dry run: would\n");
    for a in &plan.actions {
        let _ = writeln!(s, "  - {}", action(a));
    }
    s.push_str("dry run: nothing changed.\n");
    s
}

fn note(s: &mut String, n: &Note) {
    let _ = match n {
        Note::Info(t) => writeln!(s, "==> {t}"),
        Note::Detail(t) => writeln!(s, "        {t}"),
        Note::Warn(t) => writeln!(s, "yo: {t}"),
    };
}

/// One step, in words.
fn action(a: &Action) -> String {
    match a {
        Action::Fetch { what, .. } => format!("fetch {what}"),
        Action::AddWorktree { path, branch, .. } => {
            format!(
                "create worktree {} on {}",
                path.display(),
                branch_words(branch)
            )
        }
        Action::SetUpstream {
            remote,
            merge,
            branch,
            ..
        } => {
            format!("set {branch} to pull {remote} {merge}")
        }
        Action::MirrorFiles { files, .. } => {
            format!(
                "copy {} from the main clone, if gitignored",
                files.join(" ")
            )
        }
        Action::MakeDir { path, what } => format!("make the {what} directory {}", path.display()),
        Action::WriteFile { path, .. } => format!("write the settings layer {}", path.display()),
        Action::Prepare(p) => p.planned().to_string(),
        Action::Ask { question, prep, .. } => {
            format!("ask: {question}\n      (yes: {})", prep.planned())
        }
        Action::PutRecord(e) => format!("record the session in the ledger as {}", e.key.0),
        Action::DropRecord(k) => format!("forget the ledger record {}", k.0),
        Action::RemoveWorktree { path, force, .. } => format!(
            "remove worktree {}{}",
            path.display(),
            if *force {
                " (forced: losing its changes)"
            } else {
                ""
            }
        ),
        Action::PruneWorktrees { repo } => format!("prune {}'s worktrees", repo.display()),
        Action::SweepWorktree {
            path,
            delete_branch,
            ..
        } => format!(
            "remove worktree {}{}",
            path.display(),
            delete_branch
                .as_deref()
                .map(|b| format!(" and branch {b}"))
                .unwrap_or_default()
        ),
        Action::CloseOwnTab { .. } => "close this tab".to_string(),
        Action::CloseTab { tab, .. } => format!("close its tab {tab}"),
        Action::EndSession {
            harness,
            pid,
            after_close,
            ..
        } => {
            if after_close.is_some() {
                format!(
                    "end its {harness} session (pid {pid}) if it's still running once the tab closes"
                )
            } else {
                format!("end its {harness} session (pid {pid}), still running")
            }
        }
        Action::QuitSession {
            harness, pid, keys, ..
        } => format!(
            "quit its {harness} session (pid {pid}) with {}, and wait for it to exit",
            keys.line
        ),
        Action::RefreshHome { path, remote, base } => format!(
            "move {} to {remote}/{base}, if it has no uncommitted changes",
            path.display()
        ),
        Action::Focus {
            pid,
            tty,
            message: Some(m),
            background: true,
            relay,
            ..
        } => format!(
            "type into the tab of pid {pid} ({}), without bringing it forward: {m}{}",
            tty.as_deref().unwrap_or("no terminal"),
            relayed(relay.as_ref().map(|r| r.name.as_str())),
        ),
        Action::Focus {
            pid,
            tty,
            message,
            relay,
            ..
        } => format!(
            "bring forward the tab of pid {pid} ({}){}{}",
            tty.as_deref().unwrap_or("no terminal"),
            message
                .as_deref()
                .map(|m| format!(", then type: {m}"))
                .unwrap_or_default(),
            relayed(relay.as_ref().map(|r| r.name.as_str())),
        ),
        Action::Relay { to, message, .. } => {
            format!(
                "relay to {}, as another session's message: {message}",
                to.name
            )
        }
        Action::StartBackground {
            label,
            dir,
            call,
            woke,
            ..
        } => format!(
            "{} [{label}] in the background in {}\n      {}",
            if *woke { "start again" } else { "start" },
            dir.display(),
            call.line()
        ),
        Action::StopBackground {
            harness,
            call,
            detached,
            ..
        } => format!(
            "stop its {harness} background session{}\n      {}",
            if *detached { ", once yo is done" } else { "" },
            call.line()
        ),
        Action::SendBackground {
            harness, message, ..
        } => format!("send to its {harness} background session, in your voice: {message}"),
        Action::TakeOver {
            tab,
            launch,
            message,
            background,
            relay,
            ..
        } => {
            let typed = message
                .as_deref()
                .map(|m| format!(", then type: {m}"))
                .unwrap_or_default();
            if *background {
                let at = tab
                    .as_deref()
                    .map(|t| format!(" ({t})"))
                    .unwrap_or_default();
                return format!(
                    "type into the tab taking it over{at}, if one still is, without bringing it forward: {}\n      (if none is: relay it{})",
                    message.as_deref().unwrap_or_default(),
                    relay
                        .as_ref()
                        .map(|t| format!(" to {}", t.name))
                        .unwrap_or_else(|| ", which can't reach it: not delivered".into()),
                );
            }
            let (tab, open) = match tab.as_deref() {
                Some(t) => (
                    format!("bring forward the tab taking it over ({t}) if it still is, "),
                    "else open",
                ),
                None => (String::new(), "open"),
            };
            format!(
                "{tab}{open} [{}] taking it over{typed}\n      {}",
                launch.title,
                launch.argv.line()
            )
        }
        Action::Launch(l) => format!(
            "open [{}] in {}{}\n      {}",
            l.title,
            l.dir.display(),
            if l.reuse {
                ", in the tab it ran in if that's still open and free"
            } else {
                ""
            },
            l.argv.line()
        ),
    }
}

/// What a focus does with its message when yo can't find the tab.
fn relayed(to: Option<&str>) -> String {
    to.map(|t| format!("\n      (if yo can't find its tab: relay it to {t})"))
        .unwrap_or_default()
}

fn branch_words(b: &BranchSpec) -> String {
    match b {
        BranchSpec::Existing(b) => format!("{b} (REUSING existing local branch, as-is)"),
        BranchSpec::Track { branch, start } => {
            format!("{branch} (new local branch tracking {start})")
        }
        BranchSpec::New { branch, start } => format!("{branch} (new, from {start})"),
        BranchSpec::Detached(start) => format!("no branch (detached at {start})"),
    }
}

/// Progress as a plan runs, in bash's words where it had them.
pub struct Progress<'a> {
    out: &'a mut dyn std::io::Write,
    /// Whether the person can be asked, on the terminal.
    asking: bool,
}

impl<'a> Progress<'a> {
    pub fn new(out: &'a mut dyn std::io::Write) -> Self {
        Progress { out, asking: false }
    }

    /// Asks the plan's questions on the terminal (`/dev/tty`).
    pub fn asking(mut self, yes: bool) -> Self {
        self.asking = yes;
        self
    }

    fn put(&mut self, s: &str) {
        let _ = self.out.write_all(s.as_bytes());
    }

    pub fn finish(&mut self) -> std::io::Result<()> {
        self.out.write_all(b"==> ready.\n")
    }
}

impl Report for Progress<'_> {
    fn note(&mut self, n: &Note) {
        let mut s = String::new();
        note(&mut s, n);
        self.put(&s);
    }

    /// A yes unless the answer is no.
    fn ask(&mut self, question: &str) -> bool {
        self.asking && crate::run::ask_yes(question, true)
    }

    fn doing(&mut self, a: &Action) {
        let s = match a {
            Action::Fetch { what, .. } => format!("==> fetching {what}\n"),
            Action::AddWorktree {
                path,
                branch: BranchSpec::Detached(start),
                ..
            } => format!("==> worktree add --detach {} {start}\n", path.display()),
            Action::AddWorktree { path, branch, .. } => format!(
                "==> creating worktree: {}\n        branch: {}\n",
                path.display(),
                branch_words(branch)
            ),
            Action::SetUpstream { remote, merge, .. } => {
                format!("        tracking {remote} {merge} — git pull refreshes the PR\n")
            }
            Action::MakeDir { path, what } => format!("==> {what}: {}\n", path.display()),
            Action::Prepare(p) => format!("==> {}\n", p.doing()),
            Action::Ask { .. } => String::new(),
            Action::MirrorFiles { .. } | Action::WriteFile { .. } => String::new(),
            Action::PutRecord(e) => {
                let r = &e.record;
                let mut s = String::new();
                let mut line = |k: &str, v: &Option<String>| {
                    if let Some(v) = v {
                        let _ = writeln!(s, "        {k:<10}{v}");
                    }
                };
                line("codename:", &r.codename);
                line("session:", &r.session_id);
                line(
                    "agent:",
                    &r.agent.as_ref().map(|a| match &r.remote_control {
                        Some(rc) => format!("{a} (Remote Control: {rc})"),
                        None => a.clone(),
                    }),
                );
                line("brief:", &r.brief);
                s
            }
            // It may take a few seconds.
            Action::QuitSession {
                harness, pid, keys, ..
            } => format!(
                "==> quitting its {harness} session (pid {pid}) with {}\n",
                keys.line
            ),
            Action::Launch(_)
            | Action::StartBackground { .. }
            | Action::StopBackground { .. }
            | Action::SendBackground { .. }
            | Action::TakeOver { .. }
            | Action::Focus { .. }
            | Action::Relay { .. }
            | Action::DropRecord(_)
            | Action::RemoveWorktree { .. }
            | Action::PruneWorktrees { .. }
            | Action::SweepWorktree { .. }
            | Action::CloseOwnTab { .. }
            | Action::CloseTab { .. }
            | Action::EndSession { .. }
            | Action::RefreshHome { .. } => String::new(),
        };
        self.put(&s);
    }

    fn launched(&mut self, spec: &LaunchSpec, l: &Launched) {
        let s = match l {
            Launched::Dry { line } => format!(
                "dry launch: [{}] in {}\n  {line}\n",
                spec.title,
                spec.dir.display()
            ),
            Launched::Opened {
                opened, warnings, ..
            } => {
                let mut s = String::new();
                for w in warnings {
                    let _ = writeln!(s, "yo: {w}");
                }
                let _ = writeln!(s, "==> opened {opened}");
                s
            }
            Launched::Reused { here: false, .. } => {
                format!("==> reopened '{}' in the tab it ran in\n", spec.title)
            }
            Launched::Reused { here: true, .. } => {
                format!("==> reopening '{}' here, once yo is done\n", spec.title)
            }
        };
        self.put(&s);
    }
}
