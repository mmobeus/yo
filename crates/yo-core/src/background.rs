//! Background sessions, as a plan runs them: starting one through its
//! harness ([`crate::harness::Background`]), taking one over in a tab, and
//! stopping one. See "Background sessions" in the design.

use std::path::Path;
use std::time::Duration;

use crate::events::Via;
use crate::harness::{Argv, Background, BgCall, LiveSession, ServerCall};
use crate::ledger::Key;
use crate::plan::{Note, Report};
use crate::runner::{Focused, LaunchSpec, Launched, Runner, Runners, Tabs, Typed};
use crate::sys::CommandSpec;
use crate::{Ctx, Error, Result};

/// How long a start waits for the harness to have the new session's id.
const ID_WAIT: Duration = Duration::from_secs(5);
/// How long typing into a new takeover tab waits for the takeover to be
/// running in it, and then for the session (a stopped one starts again).
const ATTACH_WAIT: Duration = Duration::from_secs(10);
const LIVE_WAIT: Duration = Duration::from_secs(20);
/// Then how long it waits for the takeover to draw: typed sooner, Claude
/// 2.1.333 took the text but not its Enter.
const SETTLE: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(250);

fn background_of<'a>(ctx: &'a Ctx, harness: &str) -> Result<&'a dyn Background> {
    ctx.harness(harness)?
        .background()
        .ok_or_else(|| crate::harness::no_background(harness))
}

/// The live session `harness` runs in the background as `bg`.
fn live_bg(ctx: &Ctx, harness: &str, bg: &str) -> Option<LiveSession> {
    ctx.live()
        .into_iter()
        .find(|l| l.harness == harness && l.background.as_deref() == Some(bg))
}

/// Waits up to `max` for `f` to give something.
fn wait_for<T>(ctx: &Ctx, max: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let mut waited = Duration::ZERO;
    loop {
        if let Some(t) = f() {
            return Some(t);
        }
        if waited >= max {
            return None;
        }
        ctx.sys.sleep(POLL);
        waited += POLL;
    }
}

/// A command a background mode gave, run in `dir` by `sh` (it's shell
/// words, and may set variables).
fn sh(argv: &Argv, dir: &Path) -> CommandSpec {
    CommandSpec::new("sh")
        .args(["-c".to_string(), argv.line()])
        .cwd(dir.to_path_buf())
}

fn first_line(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// [`crate::plan::Action::StartBackground`].
pub struct Start<'a> {
    pub harness: &'a str,
    pub label: &'a str,
    pub dir: &'a Path,
    pub call: &'a BgCall,
    pub record: &'a Key,
    pub woke: bool,
}

/// Starts a session in the background (or a stopped one again), and
/// records its background id and, once the harness has it, its session
/// id. With dry runners (`YO_DRY_LAUNCH`), only says what it would run.
pub fn start(ctx: &Ctx, runners: &Runners<'_>, s: &Start<'_>, out: &mut dyn Report) -> Result<()> {
    let b = background_of(ctx, s.harness)?;
    if !runners.ends_sessions() {
        out.note(&Note::Info(format!(
            "dry start in the background: [{}] in {}",
            s.label,
            s.dir.display()
        )));
        out.note(&Note::Detail(s.call.line()));
        return Ok(());
    }
    let (bg, id) = match s.call {
        BgCall::Command(argv) => {
            let bg = run_start(ctx, b, s, argv)?;
            let id = wait_for(ctx, ID_WAIT, || live_bg(ctx, s.harness, &bg).map(|l| l.id));
            (bg, id)
        }
        BgCall::Server(call) => {
            let mut notes = Vec::new();
            let got = b.call(ctx, call, &mut notes);
            for n in notes {
                out.note(&Note::Warn(n));
            }
            let bg = got?.ok_or_else(|| {
                Error::Failed(format!(
                    "{} didn't start {} in the background",
                    s.harness, s.label
                ))
            })?;
            // Its background id is its session id.
            (bg.clone(), Some(bg))
        }
    };
    if let Err(e) = ctx.ledger().set_background(s.record, &bg, id.as_deref()) {
        out.note(&Note::Warn(format!(
            "couldn't record its background id {bg} ({e}); yo won't be able to take it over"
        )));
    }
    let again = if s.woke { " again" } else { "" };
    out.note(&Note::Info(format!(
        "{} is running{again} in the background ({} {bg})",
        s.label, s.harness
    )));
    out.note(&Note::Detail(format!("take it over with: yo {}", s.label)));
    Ok(())
}

/// Runs a start that's a command, and reads its background id from what
/// it printed.
fn run_start(ctx: &Ctx, b: &dyn Background, s: &Start<'_>, argv: &Argv) -> Result<String> {
    let o =
        ctx.sys.cmd().run(&sh(argv, s.dir)).map_err(|e| {
            Error::Failed(format!("couldn't start {} in the background: {e}", s.label))
        })?;
    let said = format!(
        "{}\n{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    b.started(&said).ok_or_else(|| {
        let why = [first_line(&o.stderr), first_line(&o.stdout)]
            .into_iter()
            .find(|l| !l.is_empty())
            .map(|l| format!(": {l}"))
            .unwrap_or_default();
        Error::Failed(format!(
            "{} didn't start {} in the background{why}",
            s.harness, s.label
        ))
    })
}

/// Stops a background session, keeping its conversation. `detached`: yo
/// runs inside it, which the stop ends, so it's left to happen once yo is
/// done.
pub fn stop(
    ctx: &Ctx,
    runners: &Runners<'_>,
    harness: &str,
    label: &str,
    call: &BgCall,
    detached: bool,
    out: &mut dyn Report,
) -> Result<()> {
    let argv = match call {
        BgCall::Command(argv) => argv,
        BgCall::Server(c) => return stop_on_server(ctx, runners, harness, label, c, detached, out),
    };
    let line = argv.line();
    if !runners.ends_sessions() {
        out.note(&Note::Info(format!("dry stop: {line}")));
        return Ok(());
    }
    let _ = std::fs::create_dir_all(&ctx.paths.state);
    let dir = &ctx.paths.state;
    if detached {
        let later = Argv {
            env: Vec::new(),
            command: format!("sleep 1; {line}"),
            args: Vec::new(),
        };
        if ctx.sys.cmd().spawn(&sh(&later, dir)).is_err() {
            out.note(&Note::Warn(format!(
                "couldn't stop {label}'s {harness} background session; stop it with: {line}"
            )));
        } else {
            out.note(&Note::Info(format!(
                "stopping {label}'s {harness} background session once yo is done"
            )));
        }
        return Ok(());
    }
    match ctx.sys.cmd().run(&sh(argv, dir)) {
        Ok(o) if o.success() => out.note(&Note::Info(format!(
            "stopped {label}'s {harness} background session"
        ))),
        Ok(o) => out.note(&Note::Warn(format!(
            "couldn't stop {label}'s {harness} background session ({}); stop it with: {line}",
            first_line(&o.stderr)
        ))),
        Err(e) => out.note(&Note::Warn(format!(
            "couldn't stop {label}'s {harness} background session ({e}); stop it with: {line}"
        ))),
    }
    Ok(())
}

/// [`stop`] for a session on its harness's server: its turn interrupted,
/// unless yo runs inside that turn (`detached`), which then ends on its
/// own. Either way the server lets it go once it's idle.
fn stop_on_server(
    ctx: &Ctx,
    runners: &Runners<'_>,
    harness: &str,
    label: &str,
    call: &ServerCall,
    detached: bool,
    out: &mut dyn Report,
) -> Result<()> {
    if !runners.ends_sessions() {
        out.note(&Note::Info(format!("dry stop: {}", call.line())));
        return Ok(());
    }
    if detached || matches!(call, ServerCall::Stop { ending: true, .. }) {
        out.note(&Note::Info(format!(
            "{label}'s {harness} background session stops once this turn of its ends"
        )));
        return Ok(());
    }
    let b = background_of(ctx, harness)?;
    let mut notes = Vec::new();
    let got = b.call(ctx, call, &mut notes);
    for n in notes {
        out.note(&Note::Warn(n));
    }
    match got {
        Ok(_) => out.note(&Note::Info(format!(
            "stopped {label}'s {harness} background session"
        ))),
        Err(e) => out.note(&Note::Warn(format!(
            "couldn't stop {label}'s {harness} background session: {e}"
        ))),
    }
    Ok(())
}

/// [`crate::plan::Action::SendBackground`].
pub struct Send<'a> {
    pub harness: &'a str,
    pub label: &'a str,
    pub bg: &'a str,
    pub command: &'a str,
    pub message: &'a str,
}

/// Sends a message to a background session in the person's voice; with
/// dry runners, only says what it would send.
pub fn send(ctx: &Ctx, runners: &Runners<'_>, s: &Send<'_>, out: &mut dyn Report) -> Result<()> {
    let Send {
        harness,
        label,
        bg,
        command,
        message,
    } = *s;
    if !runners.ends_sessions() {
        out.note(&Note::Info(format!(
            "dry send to {label} ({harness} {bg}), in your voice: {message}"
        )));
        return Ok(());
    }
    let b = background_of(ctx, harness)?;
    let mut notes = Vec::new();
    let got = b.send(ctx, command, bg, message, &mut notes);
    for n in notes {
        out.note(&Note::Warn(n));
    }
    let how = got.map_err(|e| match e {
        Error::Failed(why) => {
            Error::Failed(format!("your message was not delivered to {label}: {why}"))
        }
        e => e,
    })?;
    let to = crate::plan::recipient(ctx, label, |r| r.background.as_deref() == Some(bg));
    crate::events::delivered(ctx, &to, Via::Background, message);
    out.note(&Note::Info(format!(
        "{label} runs in the background: sent your message {how}"
    )));
    Ok(())
}

/// [`crate::plan::Action::TakeOver`].
pub struct TakeOver<'a> {
    pub harness: &'a str,
    pub bg: &'a str,
    pub label: &'a str,
    pub tab: Option<&'a str>,
    pub launch: &'a LaunchSpec,
    pub message: Option<&'a str>,
    pub background: bool,
    /// See [`crate::reach::ResumeOpts::unattended`].
    pub unattended: bool,
}

/// What [`take_over`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Took {
    Done,
    /// Asked not to bring anything forward, and no tab takes it over:
    /// nothing was done.
    NoTab,
}

/// The terminal of the tab `tab` (in `runner`) that is taking over `bg`,
/// if there is one: a takeover tab detached or quit since shows something
/// else.
fn taking_over(
    ctx: &Ctx,
    b: &dyn Background,
    runner: &dyn Runner,
    tab: &str,
    bg: &str,
) -> Option<String> {
    takeover_tty(ctx, b, &runner.tabs(&*ctx.sys)?, tab, bg)
}

/// The terminal of the tab `tab`, among those a runner shows (`tabs`),
/// whose foreground process is taking over `bg`.
pub(crate) fn takeover_tty(
    ctx: &Ctx,
    b: &dyn Background,
    tabs: &Tabs,
    tab: &str,
    bg: &str,
) -> Option<String> {
    let procs = ctx.sys.procs();
    tabs.panes
        .iter()
        .filter(|p| p.tab == tab)
        .find(|p| {
            procs
                .foreground(&p.tty)
                .and_then(|pid| procs.command(pid))
                .is_some_and(|line| b.taking_over(&line, bg))
        })
        .map(|p| p.tty.clone())
}

/// Takes over a background session: brings forward the tab already
/// taking it over, or opens one, then types the message.
pub fn take_over(
    ctx: &Ctx,
    runners: &Runners<'_>,
    t: &TakeOver<'_>,
    out: &mut dyn Report,
) -> Result<Took> {
    let b = background_of(ctx, t.harness)?;
    let sys = &*ctx.sys;
    let kind = t.launch.runner;
    let runner = runners.get(kind);
    let label = t.label;
    let delivered = |m: &str| {
        let to = crate::plan::recipient(ctx, label, |r| r.background.as_deref() == Some(t.bg));
        crate::events::delivered(ctx, &to, Via::Typed, m);
    };
    let typed = if t.message.is_some() {
        " and typed your message"
    } else {
        ""
    };
    if let Some(tab) = t.tab
        && let Some(tty) = taking_over(ctx, b, runner, tab, t.bg)
    {
        let mut quiet = t.message.filter(|_| t.background);
        // As for any session: an Enter nobody sees mustn't answer a prompt.
        if quiet.is_some()
            && let Some(n) = crate::reach::unseen(
                ctx,
                t.harness,
                live_bg(ctx, t.harness, t.bg).as_ref(),
                label,
                t.unattended,
            )?
        {
            out.note(&n);
            quiet = None;
        }
        if let Some(m) = quiet {
            match runner.type_line(sys, &tty, "", m) {
                Typed::Yes => {
                    delivered(m);
                    out.note(&Note::Info(format!(
                        "{label} runs in the background: typed your message into the tab taking it over, without bringing it forward"
                    )));
                }
                Typed::Dry => out.note(&Note::Info(format!(
                    "dry type: {tty}, without bringing it forward: {m}"
                ))),
                Typed::NotFound => return Ok(Took::NoTab),
            }
            return Ok(Took::Done);
        }
        let focused = crate::reach::focus(
            ctx,
            runner,
            t.harness,
            live_bg(ctx, t.harness, t.bg).as_ref(),
            Some(&tty),
            Some(tab),
            t.message,
        )?;
        if let Some(m) = t.message
            && matches!(focused, Focused::Yes | Focused::NoClient { .. })
        {
            delivered(m);
        }
        match focused {
            Focused::Yes => {
                out.note(&Note::Info(format!(
                    "{label} runs in the background: brought forward the tab taking it over{typed}"
                )));
                return Ok(Took::Done);
            }
            Focused::Dry { tty } => {
                out.note(&Note::Info(format!(
                    "dry focus: {tty}{}",
                    t.message
                        .map(|m| format!(", then type: {m}"))
                        .unwrap_or_default()
                )));
                return Ok(Took::Done);
            }
            Focused::TabOnly => {
                out.note(&Note::Info(format!(
                    "{label} runs in the background: brought forward the tab taking it over, which is showing something else ({})",
                    kind.hidden_view()
                )));
                out.note(&Note::Detail(if t.message.is_some() {
                    "switch it to the chat; your message was not typed".to_string()
                } else {
                    "switch it to the chat".to_string()
                }));
                return Ok(Took::Done);
            }
            Focused::NoClient { attach } => {
                out.note(&Note::Info(format!(
                    "{label} runs in the background: selected the {} window taking it over{typed}, but no client is attached to show it",
                    kind.name()
                )));
                out.note(&Note::Detail(format!("see it with: {attach}")));
                return Ok(Took::Done);
            }
            // Gone between looking and focusing: open another.
            Focused::NotFound => {}
        }
    }
    if t.background {
        return Ok(Took::NoTab);
    }
    if runners.ends_sessions() {
        let mut notes = Vec::new();
        let got = b.ready(ctx, &t.launch.argv.command, &mut notes);
        for n in notes {
            out.note(&Note::Warn(n));
        }
        got?;
    }
    let l = runner.launch(sys, t.launch)?;
    let tab = match &l {
        Launched::Opened { tab, .. } | Launched::Reused { tab, .. } => tab.clone(),
        Launched::Dry { .. } => None,
    };
    if let (Some(tab), Some(k)) = (&tab, &t.launch.record) {
        let _ = ctx.ledger().set_tab(k, kind, tab);
    }
    out.launched(t.launch, &l);
    let Some(m) = t.message else {
        return Ok(Took::Done);
    };
    if let Launched::Dry { .. } = l {
        out.note(&Note::Detail(format!(
            "dry type, once it's taken over: {m}"
        )));
        return Ok(Took::Done);
    }
    let lost = |why: &str| {
        Note::Warn(format!(
            "{why}, so your message was not typed into {label}: type it there yourself"
        ))
    };
    let Some(tab) = tab else {
        out.note(&lost(&format!(
            "{} didn't say which tab it opened",
            kind.name()
        )));
        return Ok(Took::Done);
    };
    let Some(tty) = wait_for(ctx, ATTACH_WAIT, || taking_over(ctx, b, runner, &tab, t.bg)) else {
        out.note(&lost("the new tab isn't taking it over"));
        return Ok(Took::Done);
    };
    if wait_for(ctx, LIVE_WAIT, || live_bg(ctx, t.harness, t.bg)).is_none() {
        out.note(&lost("it hasn't started"));
        return Ok(Took::Done);
    }
    sys.sleep(SETTLE);
    // Checked again just before typing: had the takeover exited meanwhile,
    // its tab is back at a shell, which would run the message.
    if taking_over(ctx, b, runner, &tab, t.bg).as_deref() != Some(tty.as_str()) {
        out.note(&lost("the new tab is no longer taking it over"));
        return Ok(Took::Done);
    }
    match runner.type_line(sys, &tty, "", m) {
        Typed::Yes => {
            delivered(m);
            out.note(&Note::Detail("typed your message into it".into()));
        }
        Typed::Dry => out.note(&Note::Detail(format!("dry type: {tty}: {m}"))),
        Typed::NotFound => out.note(&lost(&format!("yo couldn't find its terminal ({tty})"))),
    }
    Ok(Took::Done)
}

#[cfg(test)]
mod tests;
