//! `yo down` and `yo sweep`: what they found, the question, and the run.

use std::io::Write;
use std::path::Path;

use yo_core::Ctx;
use yo_core::down::{
    Children, DownOpts, Found, children_lines, describe, note_lines, plan_down, plan_down_children,
    plan_down_named, worktree_lines,
};
use yo_core::harness::BgCall;
use yo_core::plan::{Action, Note, Plan, Report, execute};
use yo_core::runner::{LaunchSpec, Launched};
use yo_core::sweep::{SweepOpts, plan_sweep};

use crate::cli::{Down, Sweep};
use crate::ledger_cmds::{ambiguous, as_dir};
use crate::render;
use crate::run::runners;

type Res = Result<i32, Box<dyn std::error::Error>>;

/// Lines from the core's wording, each on its own line.
fn say(out: &mut dyn Write, lines: &[String]) -> std::io::Result<()> {
    for l in lines {
        writeln!(out, "{l}")?;
    }
    Ok(())
}

/// A yes from stdin (through `Sys`, so tests answer it); end of input is a no.
fn confirm(ctx: &Ctx, out: &mut dyn Write, q: &str) -> bool {
    let _ = write!(out, "{q} [y/N] ");
    let _ = out.flush();
    let ans = ctx.sys.read_answer().unwrap_or_default();
    matches!(ans.trim(), "y" | "Y" | "yes" | "YES")
}

pub fn down(ctx: &Ctx, d: &Down, cwd: &Path, out: &mut dyn Write) -> Res {
    if let Some(name) = &d.name {
        return down_named(ctx, d, name, cwd, out);
    }
    if d.children {
        return down_children(ctx, d, out);
    }
    let runners = runners(ctx);
    let (found, plan) = plan_down(
        ctx,
        &runners,
        cwd,
        DownOpts {
            yes: d.yes,
            discard: d.discard,
        },
    )?;
    let shared = ctx.inside_shared();
    let pane = ctx.own_pane();
    let in_tab = pane.is_some();
    // The runner whose tab yo is in, else every one yo could have been in.
    let runner = pane
        .map(|p| p.runner.name().to_string())
        .unwrap_or_else(yo_core::runner::names);
    // A session still running that yo will end itself, from outside it.
    let ending = plan.actions.iter().find_map(|a| match a {
        Action::EndSession {
            harness,
            pid,
            after_close: None,
            ..
        } => Some(format!("{harness} (pid {pid})")),
        _ => None,
    });
    // A background session, stopped through its harness rather than ended.
    let stopping = plan.actions.iter().find_map(|a| match a {
        Action::StopBackground {
            harness,
            call,
            detached,
            ..
        } => Some((
            harness.clone(),
            match call {
                BgCall::Command(_) => format!("{harness} stop"),
                BgCall::Server(_) => "its turn interrupted".to_string(),
            },
            *detached,
        )),
        _ => None,
    });
    let takeover = plan.actions.iter().find_map(|a| match a {
        Action::CloseTab { tab, .. } => Some(tab.clone()),
        _ => None,
    });
    let tab = match (&stopping, &ending, in_tab) {
        (Some((h, how, detached)), _, _) => format!(
            "  stop its {h} background session ({how}){}{}{}.",
            if *detached { ", once yo is done" } else { "" },
            takeover
                .map(|t| format!(", and close the tab taking it over ({t})"))
                .unwrap_or_default(),
            if in_tab {
                format!(", and close this {runner} tab")
            } else {
                String::new()
            },
        ),
        (None, ending, in_tab) => match (ending, in_tab) {
            (Some(s), true) => {
                format!("  end its {s}, still running, and close this {runner} tab.")
            }
            (Some(s), false) => {
                format!("  end its {s}, still running (not inside {runner}: no tab to close)")
            }
            (None, true) => format!("  and close this {runner} tab, which ends the session in it."),
            // The notes say why.
            (None, false) if shared => "  close no tab".to_string(),
            (None, false) => format!("  (not inside {runner}: no tab to close)"),
        },
    };
    let lead = |what: &str| {
        if d.dry_run {
            format!("Tearing down this {what} would:")
        } else {
            format!("About to tear down this {what}:")
        }
    };
    let (question, dirty, done) = match &found {
        Found::InPlace { dir, key } => {
            writeln!(out, "{}", lead("session"))?;
            writeln!(
                out,
                "  leave {} exactly as it is (no yo worktree here)",
                dir.display()
            )?;
            match key {
                Some(k) => writeln!(out, "  forget it in yo's session ledger ({})", k.0)?,
                None => writeln!(
                    out,
                    "  (no single ledger record for it here — yo forget <name> if one lingers)"
                )?,
            }
            writeln!(out, "{tab}")?;
            say(out, &note_lines(&plan.notes))?;
            let q = if shared {
                "Forget this session?"
            } else if stopping.is_some() {
                "Stop its background session?"
            } else if ending.is_some() {
                "End its session and close this tab?"
            } else {
                "Close this tab?"
            };
            (q, false, None)
        }
        Found::Worktree {
            repo,
            worktree,
            branch,
            dirty,
            unpushed,
            base,
        } => {
            writeln!(out, "{}", lead("work session"))?;
            say(
                out,
                &worktree_lines(repo, worktree, branch, dirty, unpushed, base),
            )?;
            writeln!(out, "\n{tab}")?;
            say(out, &note_lines(&plan.notes))?;
            (
                if shared {
                    "Remove the worktree?"
                } else if stopping.is_some() {
                    "Remove the worktree and stop its background session?"
                } else if ending.is_some() {
                    "Remove the worktree, end its session and close this tab?"
                } else {
                    "Remove the worktree and close this tab?"
                },
                !dirty.is_empty(),
                Some(format!("worktree removed; branch '{branch}' kept.")),
            )
        }
    };
    if d.dry_run {
        if dirty {
            writeln!(
                out,
                "dry run: nothing changed. Uncommitted work means --yes alone will refuse; add --discard to lose it."
            )?;
        } else {
            writeln!(out, "dry run: nothing changed.")?;
        }
        return Ok(0);
    }
    if !d.yes && !confirm(ctx, out, question) {
        writeln!(out, "aborted.")?;
        return Ok(0);
    }
    // Everything but ending the session and closing the tab (either may end
    // yo), then say so.
    let (close, rest): (Vec<Action>, Vec<Action>) = plan
        .actions
        .into_iter()
        .partition(|a| matches!(a, Action::CloseOwnTab { .. } | Action::EndSession { .. }));
    let mut report = render::Progress::new(out);
    execute(
        ctx,
        &Plan {
            notes: vec![],
            actions: rest,
        },
        &runners,
        &mut report,
    )?;
    if let Some(done) = done {
        writeln!(out, "{done}")?;
    }
    let mut report = render::Progress::new(out);
    execute(
        ctx,
        &Plan {
            notes: vec![],
            actions: close,
        },
        &runners,
        &mut report,
    )?;
    Ok(0)
}

/// `yo down NAME`: tears down another session, from outside it.
fn down_named(ctx: &Ctx, d: &Down, q: &str, cwd: &Path, out: &mut dyn Write) -> Res {
    let q = as_dir(cwd, q);
    let e = match ctx.ledger().get(&q) {
        Ok(Some(e)) => e,
        Ok(None) => {
            return Err(format!("no session matches '{q}' (yo sessions lists them)").into());
        }
        Err(hits) => return Err(ambiguous(ctx, &q, &hits)),
    };
    let runners = runners(ctx);
    let (other, plan) = plan_down_named(
        ctx,
        &runners,
        &e,
        DownOpts {
            yes: d.yes,
            discard: d.discard,
        },
    )?;
    let name = &other.name;
    if d.dry_run {
        writeln!(out, "Tearing down {name} would:")?;
    } else {
        writeln!(out, "About to tear down {name}:")?;
    }
    say(out, &describe(&other, &plan))?;
    let dirty = matches!(&other.found, Found::Worktree { dirty, .. } if !dirty.is_empty());
    if d.dry_run {
        if dirty {
            writeln!(
                out,
                "dry run: nothing changed. Uncommitted work means --yes alone will refuse; add --discard to lose it."
            )?;
        } else {
            writeln!(out, "dry run: nothing changed.")?;
        }
        return Ok(0);
    }
    let question = if other.activity.working() {
        format!("{name} may still be working. Tear it down anyway?")
    } else {
        format!("Tear down {name}?")
    };
    if !d.yes && !confirm(ctx, out, &question) {
        writeln!(out, "aborted.")?;
        return Ok(0);
    }
    let mut report = render::Progress::new(out);
    execute(ctx, &plan, &runners, &mut report)?;
    if let Found::Worktree { branch, .. } = &other.found {
        writeln!(out, "worktree removed; branch '{branch}' kept.")?;
    }
    writeln!(out, "{name} torn down.")?;
    Ok(0)
}

/// `yo down --children`: tears down the sessions this one started that
/// are done, skipping (and listing) those that may still be working or
/// would lose uncommitted work.
fn down_children(ctx: &Ctx, d: &Down, out: &mut dyn Write) -> Res {
    let runners = runners(ctx);
    let c = plan_down_children(
        ctx,
        &runners,
        DownOpts {
            yes: d.yes,
            discard: d.discard,
        },
    )?;
    if c.go.is_empty() && c.skipped.is_empty() {
        writeln!(out, "no sessions in the ledger were started from this one.")?;
        return Ok(0);
    }
    say(out, &children_lines(&c, d.dry_run))?;
    let Children { go, .. } = c;
    if go.is_empty() {
        writeln!(out, "nothing to tear down.")?;
        return Ok(0);
    }
    if d.dry_run {
        writeln!(out, "dry run: nothing changed.")?;
        return Ok(0);
    }
    let names: Vec<&str> = go.iter().map(|(o, _)| o.name.as_str()).collect();
    if !d.yes && !confirm(ctx, out, &format!("Tear down {}?", names.join(", "))) {
        writeln!(out, "aborted.")?;
        return Ok(0);
    }
    // One that fails doesn't stop the rest.
    let mut failed = Vec::new();
    for (other, plan) in &go {
        writeln!(out, "==> {}", other.name)?;
        let mut report = render::Progress::new(out);
        if let Err(e) = execute(ctx, plan, &runners, &mut report) {
            writeln!(out, "  ! {}: {e}", other.name)?;
            failed.push(other.name.as_str());
        }
    }
    let done: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !failed.contains(n))
        .collect();
    if !done.is_empty() {
        writeln!(out, "torn down: {}.", done.join(", "))?;
    }
    if failed.is_empty() {
        Ok(0)
    } else {
        writeln!(out, "not torn down: {}.", failed.join(", "))?;
        Ok(1)
    }
}

/// Sweep's progress, in bash's words.
struct Swept<'a>(&'a mut dyn Write);

impl Report for Swept<'_> {
    fn note(&mut self, n: &Note) {
        let _ = match n {
            Note::Info(s) => writeln!(self.0, "  {s}"),
            Note::Detail(s) => writeln!(self.0, "    {s}"),
            Note::Warn(s) => writeln!(self.0, "  ! {s}"),
        };
    }
    fn doing(&mut self, _: &Action) {}
    fn launched(&mut self, _: &LaunchSpec, _: &Launched) {}
}

pub fn sweep(ctx: &Ctx, s: &Sweep, cwd: &Path, out: &mut dyn Write, err: &mut dyn Write) -> Res {
    // Adopt live sessions first, so one yo didn't start holds its worktree
    // through the ledger too.
    let _ = ctx.ledger().sync(&ctx.sync_clones(), &ctx.live());
    let (reports, notes, plan) = plan_sweep(
        ctx,
        cwd,
        &SweepOpts {
            delete_branches: s.delete_branches,
            include_stale: s.include_stale,
            include_suspended: s.include_suspended,
            repos: s.repos.clone(),
            only: None,
        },
    )?;
    for n in &notes {
        let (Note::Info(t) | Note::Detail(t) | Note::Warn(t)) = n;
        writeln!(err, "yo: {t}")?;
    }
    let mut total = 0;
    for r in &reports {
        if r.missing {
            let path = ctx
                .registry
                .repo(&r.key)
                .map(|x| x.path.display().to_string())
                .unwrap_or_default();
            writeln!(out, "\n{}: no clone at {path} — skipped", r.key)?;
            continue;
        }
        total += r.rows.len();
        writeln!(
            out,
            "\n{}  ({} worktrees, base {})",
            r.key,
            r.rows.len(),
            r.base
        )?;
        writeln!(out, "{}", "-".repeat(96))?;
        for row in &r.rows {
            let name = row
                .worktree
                .path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            writeln!(
                out,
                "  {:<5} {:<32} {:<40} {}",
                row.verdict.as_str(),
                name,
                row.worktree.branch.as_deref().unwrap_or("(detached)"),
                row.why
            )?;
        }
    }
    let removable = plan
        .actions
        .iter()
        .filter(|a| matches!(a, Action::SweepWorktree { .. }))
        .count();
    writeln!(out, "\n{removable} of {total} worktrees removable.")?;
    if removable == 0 {
        return Ok(0);
    }
    if !s.apply {
        writeln!(
            out,
            "Dry run. Re-run with --apply to remove{}",
            if s.delete_branches {
                "."
            } else {
                ", --delete-branches to drop their branches too."
            }
        )?;
        return Ok(0);
    }
    execute(ctx, &plan, &runners(ctx), &mut Swept(out))?;
    Ok(0)
}
