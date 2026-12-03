//! Running a parsed command line against the core.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use yo_core::Ctx;
use yo_core::create::{CreateRequest, plan_create, unplaced};
use yo_core::ledger::State;
use yo_core::paths::Paths;
use yo_core::place::{self, PlaceTo};
use yo_core::plan::{Note, Plan, Report, execute};
use yo_core::reach::{
    ResumeOpts, Running, Typing, Via, ensure_guest, plan_focus, plan_reach, plan_relay_to,
    where_live,
};
use yo_core::registry::Mode;
use yo_core::resolve::{Ambiguous, HomeTarget, Resolved, resolve};
use yo_core::runner::terminal_rows;
use yo_core::runner::{Retype, RunnerKind, Runners, Shown, WindowChoice};
use yo_core::status::Lister;
use yo_core::sys::Sys;

use crate::cli::{Cli, Command, ConfigCmd, Messages, Output, Sessions, Up, Window};
use crate::{ledger_cmds, render, teardown};

/// Runs `cli`, writing to `out` and `err`, and returns the exit status.
pub fn run(
    cli: &Cli,
    sys: Arc<dyn Sys>,
    cwd: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    match go(cli, sys, cwd, out, err) {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(err, "yo: {e}");
            1
        }
    }
}

/// `yo _api`: the yo API (yo-local, as `yo tui` has it) served on `input`
/// and `output` until `input` ends. What goes wrong outside a call goes to
/// `err`.
pub fn api(
    sys: Arc<dyn Sys>,
    cwd: &Path,
    input: impl std::io::BufRead,
    output: impl Write,
    err: &mut dyn Write,
) -> i32 {
    let served = Ctx::load(sys, cwd)
        .map_err(|e| e.to_string())
        .and_then(|ctx| {
            let runners = runners(&ctx);
            let mut local = yo_local::Local::new(ctx, runners, cwd.to_path_buf());
            yo_client::serve(&mut local, input, output).map_err(|e| e.to_string())
        });
    match served {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "yo _api: {e}");
            1
        }
    }
}

fn go(
    cli: &Cli,
    sys: Arc<dyn Sys>,
    cwd: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    if let Some(Command::Setup(s)) = &cli.command {
        return crate::setup::setup(sys, s, cwd, out);
    }
    if yo_core::setup::stale(&*sys, &Paths::new(&*sys)) {
        writeln!(
            err,
            "yo: the skills and settings yo setup installed are from another version of yo; run yo setup to update them"
        )?;
    }
    match &cli.command {
        None => return up(&cli.up, sys, cwd, out),
        Some(Command::Resume(r)) => {
            return ledger_cmds::resume(&mut loaded(sys, cwd, false)?, r, cwd, out);
        }
        Some(Command::ResumeAll(r)) => {
            return ledger_cmds::resume_all(&mut loaded(sys, cwd, r.dry_run)?, r, out);
        }
        Some(Command::Adopt(a)) => return ledger_cmds::adopt(&Ctx::load(sys, cwd)?, a, cwd, out),
        Some(Command::Forget { query }) => {
            return ledger_cmds::forget(&loaded(sys, cwd, false)?, query, cwd, out);
        }
        Some(Command::Title { title }) => {
            return ledger_cmds::title(&Ctx::load(sys, cwd)?, title.as_deref(), cwd, out);
        }
        Some(Command::Agent(a)) => return agent(&loaded(sys, cwd, a.dry_run)?, a, out),
        Some(Command::Config {
            command:
                Some(ConfigCmd::AddRepo {
                    target,
                    profile,
                    key,
                }),
        }) => {
            let mut ctx = Ctx::load(sys, cwd)?;
            let notes = place::add_repo(&mut ctx, cwd, target, profile.as_deref(), key.as_deref())?;
            say(out, &notes);
            return Ok(0);
        }
        Some(Command::Config {
            command: Some(ConfigCmd::Edit),
        }) => return config_edit(&Ctx::load(sys, cwd)?, out),
        Some(Command::Down(d)) => {
            return teardown::down(&loaded(sys, cwd, d.dry_run)?, d, cwd, out);
        }
        Some(Command::EndSession { runner, id, pid }) => {
            let kind = runner_kind(runner.as_deref())?;
            let ctx = Ctx::load(sys, cwd)?;
            yo_core::end::end_session(&ctx, id, *pid, yo_core::end::after_close(kind));
            return Ok(0);
        }
        Some(Command::TypeInPane {
            runner,
            pid,
            tty,
            pane,
            title,
            marker,
            line,
        }) => {
            let retype = Retype {
                pane: pane.clone(),
                title: title.clone(),
                marker: marker.clone(),
                line: line.clone(),
            };
            let kind = runner_kind(runner.as_deref())?;
            let typed = kind.type_when_free(&*sys, *pid, tty, &retype);
            return Ok(i32::from(!typed));
        }
        Some(Command::Tui) => {
            let ctx = Ctx::load(sys, cwd)?;
            if !ctx.sys.interactive() {
                return Err("yo tui needs a terminal".into());
            }
            let runners = runners(&ctx);
            yo_tui::run(Box::new(yo_local::Local::new(
                ctx,
                runners,
                cwd.to_path_buf(),
            )))?;
            return Ok(0);
        }
        Some(Command::App) => {
            let exe = sys.exe();
            let open = yo_core::app::open(&*sys, &exe)?;
            let ran = sys.cmd().run(&open)?;
            if !ran.success() {
                return Err(format!(
                    "open couldn't open {}: {}",
                    yo_core::app::bundle(&exe).display(),
                    String::from_utf8_lossy(&ran.stderr).trim()
                )
                .into());
            }
            writeln!(out, "==> opened {}", yo_core::app::bundle(&exe).display())?;
            return Ok(0);
        }
        Some(Command::Messages(m)) => return messages(&loaded(sys, cwd, false)?, m, out),
        Some(Command::Sessions(s)) if s.watch => {
            // Each look learns the ids itself.
            return watch(&Ctx::load(sys, cwd)?, s, out);
        }
        Some(Command::Sweep(s)) => {
            return teardown::sweep(&loaded(sys, cwd, !s.apply)?, s, cwd, out, err);
        }
        Some(_) => {}
    }
    // `_hook` and `_usage` are run before this (main reads their payload).
    let Some(name) = read_only(cli.command.as_ref()) else {
        return Ok(0);
    };
    // A listing learns the ids itself.
    let ctx = if matches!(name, ReadOnly::Sessions(_)) {
        Ctx::load(sys, cwd)?
    } else {
        loaded(sys, cwd, false)?
    };
    let text = match name {
        ReadOnly::Help => render::help(&ctx),
        ReadOnly::ConfigShow => render::config_show(&ctx),
        ReadOnly::ConfigPath => format!("{}\n", ctx.paths.config.display()),
        ReadOnly::Sessions(args) => {
            if let Some(h) = &args.harness {
                ctx.harness(h)?;
            }
            // Adopts live sessions first, as bash does.
            let listing = Lister::new().look(&ctx, &runners(&ctx), &render::want(args));
            for a in &listing.adopted {
                writeln!(err, "adopted {} ({}) from a live session", a.name, a.id)?;
            }
            render::sessions(&ctx, &listing, args)?
        }
    };
    out.write_all(text.as_bytes())?;
    Ok(0)
}

/// How often `sessions --watch` looks again.
const EVERY: Duration = Duration::from_secs(2);

/// `yo sessions --watch`: the list, redrawn in place until ctrl-c (or until
/// it can't be written).
fn watch(
    ctx: &Ctx,
    args: &Sessions,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    if args.output == Some(Output::Json) {
        return Err("--watch redraws a table: it can't be used with -o json".into());
    }
    if !ctx.sys.interactive() {
        return Err("--watch needs a terminal".into());
    }
    if let Some(h) = &args.harness {
        ctx.harness(h)?;
    }
    out.write_all(render::CLEAR.as_bytes())?;
    let runners = runners(ctx);
    let want = render::want(args);
    let mut lister = Lister::new();
    loop {
        // Adopted without saying so: a note would be drawn over.
        let listing = lister.look(ctx, &runners, &want);
        let text = render::sessions(ctx, &listing, args)?;
        let frame = render::frame(&text, terminal_rows(&*ctx.sys));
        if out
            .write_all(frame.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            break;
        }
        ctx.sys.sleep(EVERY);
    }
    Ok(0)
}

/// `yo messages`: the timeline, or with `--watch`, its newest lines redrawn
/// in place until ctrl-c (or until it can't be written).
fn messages(
    ctx: &Ctx,
    args: &Messages,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    let sel = yo_core::messages::Select {
        session: args.session.clone(),
        from: args.from.clone(),
    };
    if !args.watch {
        let list = yo_core::messages::list(ctx, &sel);
        out.write_all(render::messages(&list, args, ctx.sys.unix_now(), None)?.as_bytes())?;
        return Ok(0);
    }
    if !ctx.sys.interactive() {
        return Err("--watch needs a terminal".into());
    }
    out.write_all(render::CLEAR.as_bytes())?;
    loop {
        let list = yo_core::messages::list(ctx, &sel);
        let rows = terminal_rows(&*ctx.sys);
        // The newest that fit, under the header, above the cursor's row.
        let last = rows.map_or(usize::MAX, |r| r.saturating_sub(2).max(1));
        let text = render::messages(&list, args, ctx.sys.unix_now(), Some(last))?;
        let frame = render::frame(&text, rows);
        if out
            .write_all(frame.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            break;
        }
        ctx.sys.sleep(EVERY);
    }
    Ok(0)
}

/// The context, with the ids harnesses reported since yo last looked
/// written to the ledger: for the commands that read it. Not on a `dry`
/// run, which writes nothing; a record still waiting for its id shows as
/// having none.
fn loaded(sys: Arc<dyn Sys>, cwd: &Path, dry: bool) -> yo_core::Result<Ctx> {
    let ctx = Ctx::load(sys, cwd)?;
    if !dry {
        ctx.learn_ids();
    }
    Ok(ctx)
}

/// The runner a hidden command names (`--runner`), the default kind when
/// it names none.
fn runner_kind(name: Option<&str>) -> Result<RunnerKind, String> {
    match name {
        None => Ok(RunnerKind::default()),
        Some(n) => RunnerKind::parse(n).ok_or_else(|| format!("no runner '{n}'")),
    }
}

/// The runners commands use, each session reached through the one its
/// record names: the real ones, or with `YO_DRY_LAUNCH` ones that only say
/// what they would do.
pub fn runners(ctx: &Ctx) -> Runners<'static> {
    if ctx.sys.env_nonempty("YO_DRY_LAUNCH").is_some() {
        Runners::dry()
    } else {
        Runners::real(&ctx.registry.defaults)
    }
}

/// What the runners show, to tell running sessions with a tab from those
/// without; not asked when nothing runs.
pub fn shown(ctx: &Ctx, live: &[yo_core::harness::LiveSession]) -> Shown {
    if live.is_empty() {
        return Shown::default();
    }
    runners(ctx).shown(&*ctx.sys)
}

/// Whether any flag (or `--`) was given: `yo NAME --flag` always creates.
/// `--dry-run` doesn't count, so a reach can be tried dry too.
fn has_flags(up: &Up) -> bool {
    up.dashes
        || up.repo.is_some()
        || up.profile.is_some()
        || up.here
        || up.worktree
        || up.window.new_window
        || up.window.tab
        || up.add_to.is_some()
        || up.title.is_some()
        || up.from.is_some()
        || up.model.is_some()
        || up.agent.is_some()
        || up.harness.is_some()
        || up.runner.is_some()
        || up.bg
}

/// `yo [flags] [REPO|PROFILE] [INPUT] [EXTRA]`: reach what NAME names, or
/// create a session.
fn up(
    up: &Up,
    sys: Arc<dyn Sys>,
    cwd: &Path,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    let mut ctx = loaded(sys, cwd, up.dry_run)?;
    let live = ctx.live();
    let entries = ctx.ledger().all();
    let message = up.args.get(1).cloned();
    no_focus_needs_message(up.no_focus, message.as_deref())?;
    let via = up.via.unwrap_or_default();
    if up.via.is_some() && has_flags(up) {
        return Err("--via is for messaging a running session, not for starting one".into());
    }
    let relay_text = message.as_deref().filter(|m| !m.is_empty());
    if via == Via::Relay && relay_text.is_none() {
        return Err("--via=relay needs a message: the relay only carries one".into());
    }
    let opts = ResumeOpts {
        message: message.clone(),
        background: up.no_focus,
        via,
        ..ResumeOpts::default()
    };
    let typing = Typing {
        message: message.as_deref(),
        background: up.no_focus,
        via,
    };
    let commands = crate::cli::command_names();
    let found = resolve(
        &ctx.registry,
        &entries,
        &live,
        &up.args,
        has_flags(up),
        &commands.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .map_err(|a| ambiguous(&ctx, &a))?;
    let name = up.args.first().map_or("", String::as_str);
    if via == Via::Relay {
        let plan = plan_relay_to(&ctx, &found, name, relay_text.unwrap_or_default())?;
        return run_plan(&ctx, &plan, up.dry_run, false, out);
    }
    if up.via.is_some() {
        found.check_via(name)?;
    }
    if up.no_focus {
        found.check_background(name)?;
    }
    let (plan, ready) = match found {
        Resolved::New => return create(up, &mut ctx, cwd, out),
        Resolved::NearCommand { name, command } => {
            return Err(format!(
                "'{name}' looks like `yo {command}`. To start a session named {name}, use `yo -- {name}`"
            )
            .into());
        }
        Resolved::Agent(n) => {
            let a = crate::cli::Agent {
                name: Some(n),
                message,
                no_focus: up.no_focus,
                dry_run: up.dry_run,
                model: None,
                window: Window::default(),
                via: up.via,
            };
            return agent(&ctx, &a, out);
        }
        Resolved::Live(l) => {
            let name = &up.args[0];
            (
                plan_focus(
                    &ctx,
                    &l.harness,
                    Running {
                        pid: l.pid,
                        id: Some(&l.id),
                    },
                    where_live(&ctx, &entries, &l, || shown(&ctx, &live)),
                    name,
                    None,
                    typing,
                )?,
                false,
            )
        }
        Resolved::Ledger(e, st) => {
            let label = e.record.name.clone().unwrap_or_else(|| up.args[0].clone());
            if guest_stops_dry_run(&ctx, &e, up.dry_run, out)? {
                return Ok(0);
            }
            say(out, &ensure_guest(&mut ctx, &e)?);
            let running = matches!(st, State::Running { .. });
            (plan_reach(&ctx, &e, st, &label, &opts)?, !running)
        }
        Resolved::Home { repo, target } => {
            let name = &up.args[0];
            let dir = ctx
                .registry
                .repo(&repo)
                .map(|r| r.path.clone())
                .unwrap_or_default();
            if !dir.is_dir() {
                return Err(format!(
                    "{name}'s home, repo '{repo}', has no clone at {}",
                    dir.display()
                )
                .into());
            }
            match target {
                HomeTarget::Live(l) => (
                    plan_focus(
                        &ctx,
                        &l.harness,
                        Running {
                            pid: l.pid,
                            id: Some(&l.id),
                        },
                        where_live(&ctx, &entries, &l, || shown(&ctx, &live)),
                        &format!("{name}'s home"),
                        None,
                        typing,
                    )?,
                    false,
                ),
                HomeTarget::Ledger(e, st) => {
                    let label =
                        format!("{name}'s home ({})", e.record.name.as_deref().unwrap_or(""));
                    if guest_stops_dry_run(&ctx, &e, up.dry_run, out)? {
                        return Ok(0);
                    }
                    say(out, &ensure_guest(&mut ctx, &e)?);
                    let running = matches!(st, State::Running { .. });
                    (plan_reach(&ctx, &e, st, &label, &opts)?, !running)
                }
                HomeTarget::New => {
                    writeln!(
                        out,
                        "==> starting a session in {name}'s home ({})",
                        dir.display()
                    )?;
                    let mut start = Up {
                        repo: Some(repo),
                        here: true,
                        dry_run: up.dry_run,
                        ..Up::default()
                    };
                    start.args = std::iter::once("-".to_string()).chain(message).collect();
                    return create(&start, &mut ctx, cwd, out);
                }
            }
        }
    };
    run_plan(&ctx, &plan, up.dry_run, ready, out)
}

/// `yo agent [NAME] [MESSAGE]`: lists the agents, or starts or reaches one's
/// home.
fn agent(
    ctx: &Ctx,
    a: &crate::cli::Agent,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    let Some(name) = &a.name else {
        let all = yo_core::agent::list(ctx);
        if all.is_empty() {
            writeln!(
                out,
                "no agents registered; add one under \"agents\" in {}",
                ctx.paths.config.display()
            )?;
            return Ok(0);
        }
        writeln!(out, "{:<14} {:<12} HOME", "AGENT", "REPO")?;
        for l in all {
            let home = l.home.map_or_else(
                || format!("?-worktrees/agent-{}", l.name),
                |h| h.display().to_string(),
            );
            writeln!(out, "{:<14} {:<12} {home}", l.name, l.repo)?;
        }
        return Ok(0);
    };
    no_focus_needs_message(a.no_focus, a.message.as_deref())?;
    let plan = yo_core::agent::plan_home(
        ctx,
        name,
        &ResumeOpts {
            message: a.message.clone(),
            model: a.model.clone(),
            window: window(&a.window),
            background: a.no_focus,
            via: a.via.unwrap_or_default(),
        },
    )?;
    let launches = plan
        .actions
        .iter()
        .any(|x| matches!(x, yo_core::plan::Action::Launch(_)));
    run_plan(ctx, &plan, a.dry_run, launches, out)
}

/// `--no-focus` types a message: without one, there's nothing to do in
/// the background.
fn no_focus_needs_message(
    no_focus: bool,
    message: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    if no_focus && message.is_none_or(str::is_empty) {
        return Err("--no-focus needs a message: it types one into a running session's tab without bringing the tab forward".into());
    }
    Ok(())
}

/// Under `--dry-run`, a session whose guest repo isn't registered stops
/// here: registering it (and cloning it, if its clone is gone) comes before
/// the plan, so the dry run says what it would do and changes nothing.
fn guest_stops_dry_run(
    ctx: &Ctx,
    e: &yo_core::ledger::Entry,
    dry_run: bool,
    out: &mut dyn Write,
) -> Result<bool, Box<dyn std::error::Error>> {
    let Some(guest) = dry_run
        .then(|| yo_core::reach::unregistered_guest(ctx, e))
        .flatten()
    else {
        return Ok(false);
    };
    let path = place::clone_path(ctx, &guest);
    write!(
        out,
        "dry run: {guest} isn't registered; yo would {} {} and register it as a guest, then plan the session\ndry run: nothing changed.\n",
        if path.exists() {
            "use the clone at"
        } else {
            "clone it to"
        },
        path.display()
    )?;
    Ok(true)
}

/// `yo config edit`: the config in `$EDITOR` (made first if there's none),
/// then checked.
fn config_edit(ctx: &Ctx, out: &mut dyn Write) -> Result<i32, Box<dyn std::error::Error>> {
    let cfg = &ctx.paths.config;
    if !cfg.is_file() {
        if let Some(d) = cfg.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(cfg, "{}\n")?;
    }
    let editor = ctx
        .sys
        .env_nonempty("EDITOR")
        .unwrap_or_else(|| "vi".into());
    // EDITOR may carry arguments (`code -w`), so it's run through the
    // shell, as git runs it. This is the one `sh -c` with text in it, and
    // it's allowed: the text is the user's own EDITOR, never outside data,
    // and the config's path goes in as "$1", not into the text.
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(cfg)
        .status()?;
    if !status.success() {
        return Err(format!("{editor} exited with {status}").into());
    }
    yo_core::config::Config::load(cfg)?;
    writeln!(out, "==> {} is valid", cfg.display())?;
    Ok(0)
}

/// Prints notes as progress does.
pub(crate) fn say(out: &mut dyn Write, notes: &[Note]) {
    let mut report = render::Progress::new(out);
    for n in notes {
        report.note(n);
    }
}

/// More than one session matches: list them, and ask for the id.
fn ambiguous(ctx: &Ctx, a: &Ambiguous) -> Box<dyn std::error::Error> {
    let mut s = if a.entries.is_empty() {
        format!(
            "ambiguous: {} live sessions are named '{}'\n",
            a.live, a.query
        )
    } else {
        format!(
            "ambiguous: {} sessions match '{}'\n",
            a.entries.len(),
            a.query
        )
    };
    if !a.entries.is_empty() {
        let live = ctx.live();
        s.push_str(&render::matches(ctx, &a.entries, &live, &shown(ctx, &live)));
    }
    s.push_str("yo: be more specific (use the session id)");
    s.into()
}

/// Shows a plan (`--dry-run`) or runs it, on the real runners unless
/// `YO_DRY_LAUNCH`.
fn run_plan(
    ctx: &Ctx,
    plan: &Plan,
    dry_run: bool,
    ready: bool,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    if dry_run {
        out.write_all(render::dry_run(plan).as_bytes())?;
        return Ok(0);
    }
    let mut report = render::Progress::new(out).asking(at_terminal(ctx));
    execute(ctx, plan, &runners(ctx), &mut report)?;
    if ready {
        report.finish()?;
    }
    Ok(0)
}

/// Creates a session.
fn create(
    up: &Up,
    ctx: &mut Ctx,
    cwd: &Path,
    out: &mut dyn Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    let req = CreateRequest {
        cwd: cwd.to_path_buf(),
        repo: up.repo.clone(),
        profile: up.profile.clone(),
        mode: if up.here {
            Some(Mode::Here)
        } else if up.worktree {
            Some(Mode::Worktree)
        } else {
            None
        },
        window: window(&up.window),
        add_to: up.add_to.clone(),
        title: up.title.clone(),
        from: up.from.clone(),
        model: up.model.clone(),
        agent: up.agent.clone(),
        harness: up.harness.clone(),
        runner: up.runner_kind(),
        background: up.background(),
        args: up.args.clone(),
    };
    // A URL's repo nobody registered goes somewhere first: planning the
    // worktree needs its clone.
    if let Some(owner_repo) = unplaced(ctx, &req)? {
        let to = if place::claimed_by(ctx, &owner_repo).is_some() {
            PlaceTo::Guest // the claiming profile wins in `place`
        } else if let Some(a) = &up.add_to {
            PlaceTo::parse(ctx, a)?
        } else if can_ask(ctx) {
            ask_placement(&place::choices(ctx, &owner_repo), &owner_repo)
        } else {
            PlaceTo::Guest
        };
        if up.dry_run {
            let ctx = &*ctx;
            write!(
                out,
                "dry run: {owner_repo} isn't registered; yo would {} {} and register it {}, then plan the session\ndry run: nothing changed.\n",
                if place::clone_path(ctx, &owner_repo).exists() {
                    "use the clone at"
                } else {
                    "clone it to"
                },
                place::clone_path(ctx, &owner_repo).display(),
                match (place::claimed_by(ctx, &owner_repo), &to) {
                    (Some(p), _) => format!("in profile '{p}'"),
                    (None, PlaceTo::Profile(p)) => format!("in profile '{p}'"),
                    (None, PlaceTo::NewProfile(p)) => format!("in a new profile '{p}'"),
                    (None, PlaceTo::Guest) => "as a guest".to_string(),
                }
            )?;
            return Ok(0);
        }
        let (_, notes) = place::place(ctx, &owner_repo, &to)?;
        say(out, &notes);
    }
    let plan = plan_create(ctx, &req)?;
    run_plan(ctx, &plan, up.dry_run, true, out)
}

/// Whether to ask where a repo goes: at a terminal, with a config to
/// save to.
fn can_ask(ctx: &Ctx) -> bool {
    at_terminal(ctx) && ctx.paths.config.is_file()
}

/// Whether the person can be asked (`harness::can_ask`).
pub fn at_terminal(ctx: &Ctx) -> bool {
    yo_core::harness::can_ask(&*ctx.sys)
}

/// Asks `question` on the terminal, `[Y/n]` or `[y/N]` by `default`. The
/// default is only for an empty line the person entered: a terminal that
/// can't be opened, written or read, or ctrl-d, is a no.
pub fn ask_yes(question: &str, default: bool) -> bool {
    use std::io::BufRead;
    let Ok(mut tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
    else {
        return false;
    };
    let hint = if default { "[Y/n]" } else { "[y/N]" };
    if write!(tty, "{question} {hint} ").is_err() {
        return false;
    }
    let mut ans = String::new();
    match std::io::BufReader::new(&mut tty).read_line(&mut ans) {
        Ok(n) if n > 0 => {}
        _ => return false,
    }
    match ans.trim() {
        "" => default,
        a => matches!(a, "y" | "Y" | "yes" | "YES" | "Yes"),
    }
}

/// Asks on the terminal where an unregistered repo goes; anything but a
/// valid choice is a guest.
fn ask_placement(c: &place::Choices, owner_repo: &str) -> PlaceTo {
    use std::io::BufRead;
    let Ok(mut tty) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
    else {
        return PlaceTo::Guest;
    };
    let owner = owner_repo.split('/').next().unwrap_or("");
    let mut menu = format!("{owner_repo} isn't configured. Where does it go?\n");
    for (i, p) in c.profiles.iter().enumerate() {
        menu.push_str(&format!("  [{}] add it to profile {p}\n", i + 1));
    }
    if let Some(n) = &c.new_profile {
        menu.push_str(&format!(
            "  [n] a new profile \"{n}\" that claims every {owner}/* repo\n"
        ));
    }
    menu.push_str(
        "  [g] just this once, as a guest (no shared memory, not pre-trusted)\nchoice [g]: ",
    );
    if tty.write_all(menu.as_bytes()).is_err() {
        return PlaceTo::Guest;
    }
    let mut ans = String::new();
    let _ = std::io::BufReader::new(&mut tty).read_line(&mut ans);
    place_answer(c, ans.trim())
}

/// A menu answer, as bash took it.
fn place_answer(c: &place::Choices, ans: &str) -> PlaceTo {
    match ans {
        "n" | "N" => c
            .new_profile
            .clone()
            .map_or(PlaceTo::Guest, PlaceTo::NewProfile),
        _ => ans
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| c.profiles.get(i))
            .map_or(PlaceTo::Guest, |p| PlaceTo::Profile(p.clone())),
    }
}

pub(crate) fn window(w: &Window) -> WindowChoice {
    if w.new_window {
        WindowChoice::Window
    } else if w.tab {
        WindowChoice::Tab
    } else {
        WindowChoice::Config
    }
}

enum ReadOnly<'a> {
    Help,
    ConfigShow,
    ConfigPath,
    Sessions(&'a Sessions),
}

/// The commands ported so far: the ones that only read (and `sessions`'
/// ledger sync).
fn read_only(c: Option<&Command>) -> Option<ReadOnly<'_>> {
    match c? {
        Command::Help => Some(ReadOnly::Help),
        Command::Config {
            command: None | Some(ConfigCmd::Show),
        } => Some(ReadOnly::ConfigShow),
        Command::Config {
            command: Some(ConfigCmd::Path),
        } => Some(ReadOnly::ConfigPath),
        Command::Sessions(s) => Some(ReadOnly::Sessions(s)),
        _ => None,
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn menu_answers() {
        let c = place::Choices {
            profiles: vec!["a".into(), "b".into()],
            new_profile: Some("neo".into()),
        };
        assert_eq!(place_answer(&c, ""), PlaceTo::Guest);
        assert_eq!(place_answer(&c, "g"), PlaceTo::Guest);
        assert_eq!(place_answer(&c, "2"), PlaceTo::Profile("b".into()));
        assert_eq!(place_answer(&c, "3"), PlaceTo::Guest);
        assert_eq!(place_answer(&c, "0"), PlaceTo::Guest);
        assert_eq!(place_answer(&c, "N"), PlaceTo::NewProfile("neo".into()));
        let c = place::Choices {
            new_profile: None,
            ..c
        };
        assert_eq!(place_answer(&c, "n"), PlaceTo::Guest);
    }
}
