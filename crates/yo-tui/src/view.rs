//! Drawing a frame: the filter, the sessions, the selected one's detail,
//! and the keys.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Row, Table, TableState, Wrap};
use yo_proto::{Preview, Session, State, Sweep, Verdict};

use crate::app::{App, Field, Form, Mode, Place, places};

/// The keys, as the footer shows them on the list: what acts on the
/// selected session, then the rest.
pub const KEYS: [&str; 2] = [
    "enter focus · m message · u resume · d down · D down its children · S sweep",
    "n new session · ↑↓/jk move · ! needs me · r repo · h harness · q quit",
];
pub const START_KEYS: [&str; 2] = [
    "enter write the brief in your editor, then start · esc cancel",
    "tab/↑↓ field · ←→ choose · type to fill in",
];
const SEND_KEYS: [&str; 2] = [
    "enter send · esc cancel",
    "typed into its tab if it's running, else it's resumed with it",
];
const DOWN_KEYS: [&str; 2] = ["y tear down · n/esc cancel", ""];
const BACK_KEYS: [&str; 2] = ["esc back", ""];
pub const SWEEP_KEYS: [&str; 2] = [
    "space check · a check every DEAD · enter remove the checked · esc back",
    "↑↓/jk move",
];

/// The message's height: a refusal can run long (the files it would lose).
const MESSAGE: u16 = 2;

/// A message of several lines (and their indents) as one, to wrap.
fn one_line(m: &str) -> String {
    m.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The detail pane's height, border included.
const DETAIL: u16 = 11;

pub fn draw(f: &mut Frame, app: &App) {
    let [top, body, message, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(MESSAGE),
        Constraint::Length(2),
    ])
    .areas(f.area());
    f.render_widget(Paragraph::new(heading(app)).bold(), top);
    let mut line = app.message.clone();
    let keys_now = match &app.mode {
        Mode::List => {
            list_and_detail(f, app, body);
            KEYS
        }
        Mode::Send { name, text, .. } => {
            list_and_detail(f, app, body);
            line = Some(format!("message to {name}: {text}▏"));
            SEND_KEYS
        }
        Mode::Down {
            down,
            name,
            preview,
        } => {
            let title = if down.children {
                format!(" down {name}'s children ")
            } else {
                format!(" down {name} ")
            };
            f.render_widget(preview_pane(preview.as_ref(), title), body);
            if preview.as_ref().is_some_and(|p| p.go) {
                DOWN_KEYS
            } else {
                BACK_KEYS
            }
        }
        Mode::Sweep {
            sweep,
            checked,
            at,
            asking,
        } => {
            sweep_table(f, sweep.as_ref(), checked, *at, body);
            if *asking {
                let n = checked.len();
                line = Some(format!(
                    "remove {n} worktree{}? y removes, any other key goes back",
                    if n == 1 { "" } else { "s" }
                ));
            } else if line.is_none() {
                line = sweep
                    .as_ref()
                    .filter(|s| !s.notes.is_empty())
                    .map(|s| s.notes.join(" · "));
            }
            SWEEP_KEYS
        }
        Mode::Start { options, form } => {
            f.render_widget(start_form(options.as_ref(), form), body);
            if options.is_some() {
                START_KEYS
            } else {
                BACK_KEYS
            }
        }
    };
    if let Some(m) = line {
        f.render_widget(
            Paragraph::new(one_line(&m)).wrap(Wrap { trim: true }),
            message,
        );
    }
    f.render_widget(
        Paragraph::new(keys_now.map(Line::from).to_vec()).dim(),
        keys,
    );
}

/// The sessions, and the selected one's detail under them.
fn list_and_detail(f: &mut Frame, app: &App, area: Rect) {
    let [list, detail] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(DETAIL)]).areas(area);
    sessions(f, app, list);
    if let Some(s) = app.session() {
        let now = app.listing.as_ref().map_or(0, |l| l.now);
        f.render_widget(details(s, now), detail);
    }
}

/// What a teardown would do, or that it's being looked at.
fn preview_pane(p: Option<&Preview>, title: String) -> Paragraph<'static> {
    let lines: Vec<Line> = match p {
        Some(p) => p.lines.iter().map(|l| Line::from(l.clone())).collect(),
        None => vec![Line::from("looking…")],
    };
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(Block::bordered().title(title))
}

/// The new session's form: each field, the one being filled in marked.
fn start_form(o: Option<&yo_proto::StartOptions>, form: &Form) -> Paragraph<'static> {
    let block = Block::bordered().title(" new session ");
    let Some(o) = o else {
        return Paragraph::new("looking…").block(block);
    };
    let place = match places(o).get(form.place) {
        Some(Place::Repo(r)) => format!("repo {r}"),
        Some(Place::Profile(p)) => format!("profile {p}"),
        _ => "(as yo infers it, from where yo tui runs)".into(),
    };
    let harness = form
        .harness
        .checked_sub(1)
        .and_then(|i| o.harnesses.get(i))
        .map_or_else(|| "(the config's)".into(), Clone::clone);
    let row = |field: Field, label: &str, value: String| {
        let on = form.field == field;
        let value = match field {
            Field::Place | Field::Harness | Field::Runs if on => format!("‹ {value} ›"),
            _ if on => format!("{value}▏"),
            _ => value,
        };
        let mark = if on { "> " } else { "  " };
        let line = Line::from(vec![
            Span::from(format!("{mark}{label:<14}")).dim(),
            Span::from(value),
        ]);
        if on { line.bold() } else { line }
    };
    let brief = form.brief.as_ref().map_or_else(
        || "written next, in your editor".into(),
        |b| format!("kept, {} lines: enter opens it again", b.lines().count()),
    );
    Paragraph::new(vec![
        row(Field::Place, "repo/profile", place),
        row(Field::Harness, "harness", harness),
        row(
            Field::Runs,
            "runs in",
            if form.background {
                "the background (yo --bg)".into()
            } else {
                "a tab".into()
            },
        ),
        row(Field::Model, "model", form.model.clone()),
        row(Field::Title, "title", form.title.clone()),
        row(Field::Input, "name or URL", form.input.clone()),
        Line::from(vec![
            Span::from(format!("  {:<14}", "brief")).dim(),
            Span::from(brief).dim(),
        ]),
    ])
    .block(block)
}

/// The columns of the sweep screen.
const SWEEP_COLUMNS: [&str; 6] = ["", "VERDICT", "REPO", "WORKTREE", "BRANCH", "WHY"];

/// Sweep's worktrees, each with its box: checked, not, or none (kept).
fn sweep_table(
    f: &mut Frame,
    s: Option<&Sweep>,
    checked: &std::collections::BTreeSet<String>,
    at: usize,
    area: Rect,
) {
    let Some(s) = s else {
        f.render_widget(
            Paragraph::new("looking… (sweep fetches each repo first)"),
            area,
        );
        return;
    };
    if s.rows.is_empty() {
        f.render_widget(Paragraph::new("no worktrees to sweep"), area);
        return;
    }
    let cells: Vec<[String; 6]> = s
        .rows
        .iter()
        .map(|w| {
            let check = match (w.verdict, checked.contains(&w.path)) {
                (Verdict::Keep, _) => "   ",
                (_, true) => "[x]",
                (_, false) => "[ ]",
            };
            [
                check.to_string(),
                w.verdict.as_str().to_string(),
                w.repo.clone(),
                w.path.rsplit('/').next().unwrap_or_default().to_string(),
                w.branch.clone().unwrap_or_else(|| "(detached)".into()),
                w.why.clone(),
            ]
        })
        .collect();
    let widths = widths(&SWEEP_COLUMNS, &cells);
    let rows = cells.into_iter().zip(&s.rows).map(|(c, w)| {
        let style = if w.verdict == Verdict::Keep {
            Style::new().dim()
        } else {
            Style::new()
        };
        Row::new(c).style(style)
    });
    let table = Table::new(rows, widths)
        .header(Row::new(SWEEP_COLUMNS).bold())
        .column_spacing(2)
        .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = TableState::new().with_selected(Some(at));
    f.render_stateful_widget(table, area, &mut state);
}

/// Each column as wide as its widest cell, the last taking what's left.
fn widths<const N: usize>(heads: &[&str; N], cells: &[[String; N]]) -> Vec<Constraint> {
    heads
        .iter()
        .enumerate()
        .map(|(i, h)| {
            if i == N - 1 {
                return Constraint::Fill(1);
            }
            let w = cells
                .iter()
                .map(|c| c[i].chars().count())
                .max()
                .unwrap_or(0);
            Constraint::Length(u16::try_from(w.max(h.chars().count())).unwrap_or(u16::MAX))
        })
        .collect()
}

/// `yo tui`, the filter, and how many rows of how many.
fn heading(app: &App) -> String {
    let mut on = Vec::new();
    if app.filter.needs_me {
        on.push("needs me".to_string());
    }
    if let Some(r) = &app.filter.repo {
        on.push(format!("repo {r}"));
    }
    if let Some(h) = &app.filter.harness {
        on.push(format!("harness {h}"));
    }
    let mut s = String::from("yo tui");
    if let Mode::Sweep { sweep, checked, .. } = &app.mode {
        if let Some(sw) = sweep {
            s.push_str(&format!(
                "  sweep: {} of {} worktrees checked",
                checked.len(),
                sw.rows.len()
            ));
        } else {
            s.push_str("  sweep");
        }
        return s;
    }
    if let Some(l) = &app.listing {
        s.push_str(&format!("  {} of {} sessions", l.rows.len(), l.records));
    }
    if !on.is_empty() {
        s.push_str(&format!("  ({})", on.join(", ")));
    }
    s
}

/// The columns of `yo sessions --watch`.
const COLUMNS: [&str; 9] = [
    "STATE", "NAME", "REPO", "HARNESS", "SINCE", "COST", "CONTEXT", "TOOL", "TITLE",
];

fn sessions(f: &mut Frame, app: &App, area: Rect) {
    let Some(l) = &app.listing else {
        let what = app.error.as_deref().unwrap_or("looking…");
        f.render_widget(Paragraph::new(what), area);
        return;
    };
    let empty = if l.records == 0 {
        Some("no sessions in the ledger")
    } else if l.rows.is_empty() && app.filter.needs_me {
        Some("no sessions need you")
    } else if l.rows.is_empty() {
        Some("no sessions match")
    } else {
        None
    };
    if let Some(what) = empty {
        f.render_widget(Paragraph::new(what), area);
        return;
    }
    let cells: Vec<[String; 9]> = l.rows.iter().map(|s| cells(s, l.now)).collect();
    let widths = widths(&COLUMNS, &cells);
    let rows = cells.into_iter().zip(&l.rows).map(|(c, s)| {
        let style = match s.state {
            State::NeedsYou | State::Stuck => Style::new().yellow().bold(),
            State::Ready | State::Ended | State::Gone | State::NoId => Style::new().dim(),
            _ => Style::new(),
        };
        Row::new(c).style(style)
    });
    let table = Table::new(rows, widths)
        .header(Row::new(COLUMNS).bold())
        .column_spacing(2)
        .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut state = TableState::new().with_selected(Some(app.selected));
    f.render_stateful_widget(table, area, &mut state);
}

fn cells(s: &Session, now: i64) -> [String; 9] {
    let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    [
        s.state_words.clone(),
        dash(&s.name),
        match (&s.repo, &s.profile) {
            (Some(r), _) => r.clone(),
            (None, Some(p)) => format!("({p})"),
            (None, None) => "-".into(),
        },
        s.harness.clone(),
        ago(s.since, now),
        cost(s),
        context(s),
        cut(&tool(s), CELL),
        dash(&s.title),
    ]
}

/// The widest a tool cell gets, as in `yo sessions`; the detail pane has
/// all of it.
const CELL: usize = 50;

/// `s`, cut to `max` characters with an ellipsis.
fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut c: String = s.chars().take(max.saturating_sub(1)).collect();
    c.push('…');
    c
}

fn cost(s: &Session) -> String {
    s.cost_usd
        .map_or_else(|| "-".into(), |c| format!("${c:.2}"))
}

fn context(s: &Session) -> String {
    s.context_pct
        .map_or_else(|| "-".into(), |p| format!("{p:.0}%"))
}

fn tool(s: &Session) -> String {
    match (&s.last_tool, &s.last_tool_summary) {
        (Some(t), Some(about)) => format!("{t}: {about}"),
        (Some(t), None) => t.clone(),
        (None, _) => "-".into(),
    }
}

/// The selected session: what it's for, what it last did, and where.
fn details(s: &Session, now: i64) -> Paragraph<'static> {
    let line =
        |k: &str, v: String| Line::from(vec![Span::from(format!("{k:<12}")).dim(), Span::from(v)]);
    let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    let pr =
        s.pr.as_ref()
            .map_or_else(|| "-".into(), |p| format!("#{} ({})", p.number, p.state));
    let usage = format!("{} spent, context {} full", cost(s), context(s));
    let lines = vec![
        line("title", dash(&s.title)),
        line(
            "last prompt",
            match s.last_activity {
                Some(_) => format!(
                    "{} ({} ago)",
                    dash(&s.last_prompt),
                    ago(s.last_activity, now)
                ),
                None => dash(&s.last_prompt),
            },
        ),
        line("last tool", tool(s)),
        line("branch", format!("{}  PR {pr}", dash(&s.branch))),
        line("usage", usage),
        line("worktree", s.worktree.clone()),
        line("started by", dash(&s.started_by)),
        // Last, as the one that may run long: it has what room is left.
        line("brief", dash(&s.brief).replace('\n', " ")),
    ];
    let name = s.name.clone().unwrap_or_else(|| s.key.clone());
    Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .block(Block::bordered().title(format!(" {name} · {} · {} ", s.harness, s.runner)))
}

/// How long ago, in its largest whole unit, as `yo sessions` says it.
fn ago(t: Option<i64>, now: i64) -> String {
    let Some(t) = t else { return "-".into() };
    match (now - t).max(0) {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_cell_is_cut_with_an_ellipsis() {
        assert_eq!(super::cut("Write: /a/long/path", 10), "Write: /a…");
        assert_eq!(super::cut("Bash: ls", 8), "Bash: ls");
    }
}
