//! Background sessions reached, resumed, listed and stopped, against the
//! fake `Sys` under a temporary `HOME`: a Claude `--bg` session (job
//! `8c7538c7`, pid 40), recorded as yo started it, last taken over in tab
//! `@3` of the second runner.

use std::fs;
use std::sync::Arc;

use crate::fake::{FakeSys, TempDir, ok};
use crate::ledger::{Entry, Key, Record};
use crate::plan::{Action, Note, Plan, Report, execute};
use crate::reach::{ResumeOpts, plan_reach, plan_resume};
use crate::runner::{LaunchSpec, Launched, Pane, Recorder, RunnerKind, Runners, Tabs};
use crate::{Ctx, Error};

/// What yo logged of the messages it delivered: to whom, how, and what.
fn delivered(ctx: &Ctx) -> Vec<(String, crate::events::Via, String)> {
    crate::messages::timeline(ctx)
        .into_iter()
        .map(|m| (m.to, m.via, m.text))
        .collect()
}

const JOB: &str = "8c7538c7";
const ID: &str = "8c7538c7-1111-4111-8111-111111111111";
const KEY: &str = "src__api-worktrees__feat";

struct T {
    t: TempDir,
    sys: Arc<FakeSys>,
}

impl T {
    /// The record, and (`running`) its session.
    fn new(running: bool) -> T {
        let t = TempDir::new().unwrap();
        let h = t.path().display();
        let wt = t.path().join("src/api-worktrees/feat");
        fs::create_dir_all(&wt).unwrap();
        let cfg = t.path().join("c.json");
        fs::write(
            &cfg,
            format!(r#"{{"repos": {{"api": {{"path": "{h}/src/api"}}}}}}"#),
        )
        .unwrap();
        let sys = Arc::new(FakeSys::new(t.path()));
        sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
        let me = T { t, sys };
        let mut e = Entry {
            key: Key(KEY.into()),
            record: Record {
                worktree: wt.clone(),
                session_id: Some(ID.into()),
                name: Some("feat".into()),
                title: Some("feat".into()),
                repo: Some("api".into()),
                background: Some(JOB.into()),
                runner: Some(RunnerKind::Second),
                tab: Some("@3".into()),
                ..Record::default()
            },
        };
        me.ctx().ledger().write(&mut e).unwrap();
        if running {
            me.run(&wt);
        }
        me
    }

    /// Its session file, as Claude Code 2.1.333 writes a background one:
    /// on a terminal of its supervisor's, in no tab.
    fn run(&self, wt: &std::path::Path) {
        self.run_as(wt, r#""status":"idle""#);
    }

    /// The same, with `status` (its JSON fields) saying what it's doing.
    fn run_as(&self, wt: &std::path::Path, status: &str) {
        let dir = self.t.path().join(".claude/sessions");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("40.json"),
            format!(
                r#"{{"pid":40,"sessionId":"{ID}","cwd":"{}","kind":"bg","jobId":"{JOB}","name":"feat",{status}}}"#,
                wt.display()
            ),
        )
        .unwrap();
        self.sys.add_process(40, "claude", Some("ttys050"));
    }

    fn ctx(&self) -> Ctx {
        Ctx::load(self.sys.clone(), self.t.path()).unwrap()
    }

    fn entry(&self) -> Entry {
        crate::reach::entry(&self.ctx(), KEY).unwrap()
    }

    /// Tab `tab`'s terminal `tty`, running `command` in front.
    fn shows(&self, tty: &str, pid: u32, command: &str) {
        self.sys.add_process(pid, "claude", Some(tty));
        self.sys.set_command(pid, command);
        self.sys.set_foreground(tty, pid);
    }
}

/// The second runner, showing tabs `@3` (on ttys003) and `@7` (on
/// ttys007, where it opens new ones).
fn runner() -> Recorder {
    let pane = |n: &str| Pane {
        tty: format!("/dev/ttys00{n}"),
        tab: format!("@{n}"),
        title: String::new(),
    };
    Recorder(
        std::sync::Mutex::default(),
        Some(Tabs {
            ttys: vec!["/dev/ttys003".into(), "/dev/ttys007".into()],
            tabs: vec!["@3".into(), "@7".into()],
            panes: vec![pane("3"), pane("7")],
        }),
    )
}

#[derive(Default)]
struct Said(Vec<String>);

impl Report for Said {
    fn note(&mut self, n: &Note) {
        let (Note::Info(t) | Note::Detail(t) | Note::Warn(t)) = n;
        self.0.push(t.clone());
    }
    fn doing(&mut self, _: &Action) {}
    fn launched(&mut self, spec: &LaunchSpec, _: &Launched) {
        self.0.push(format!("launched {}", spec.argv.line()));
    }
}

fn reach(t: &T, o: &ResumeOpts) -> Plan {
    let c = t.ctx();
    let e = t.entry();
    let st = crate::ledger::state_of(&e.record, &c.live());
    plan_reach(&c, &e, st, "feat", o).unwrap()
}

fn message(m: &str) -> ResumeOpts {
    ResumeOpts {
        message: Some(m.into()),
        ..ResumeOpts::default()
    }
}

#[test]
fn a_running_one_is_brought_forward_in_the_tab_taking_it_over() {
    let t = T::new(true);
    t.shows("ttys003", 41, "/usr/local/bin/claude attach 8c7538c7");
    let p = reach(&t, &message("hi"));
    assert!(matches!(&p.actions[..], [Action::TakeOver { tab: Some(tab), .. }] if tab == "@3"));
    let r = runner();
    execute(&t.ctx(), &p, &Runners::only(&r), &mut Said::default()).unwrap();
    // Idle, so at no prompt: typed first, then shown.
    assert_eq!(
        r.calls(),
        ["type /dev/ttys003 hi", r#"focus Some("@3") None"#]
    );
}

#[test]
fn with_no_tab_taking_it_over_one_is_opened_and_typed_into() {
    let t = T::new(true);
    // Tab @3 went back to its shell; the new tab @7 takes it over.
    t.shows("ttys003", 41, "-zsh");
    t.shows("ttys007", 42, "claude attach 8c7538c7");
    let p = reach(&t, &message("hi"));
    let r = runner();
    let mut said = Said::default();
    execute(&t.ctx(), &p, &Runners::only(&r), &mut said).unwrap();
    assert_eq!(r.calls(), ["launch feat", "type /dev/ttys007 hi"]);
    assert!(
        said.0[0].ends_with(" claude attach 8c7538c7"),
        "{:?}",
        said.0
    );
    // The tab it's taken over in is recorded.
    assert_eq!(t.entry().record.tab.as_deref(), Some("@7"));
    // It waited for the takeover to draw before typing.
    assert!(!t.sys.slept().is_empty());
}

#[test]
fn a_takeover_that_exits_before_typing_gets_no_typing() {
    let t = T::new(true);
    t.shows("ttys003", 41, "-zsh");
    t.shows("ttys007", 42, "claude attach 8c7538c7");
    // While yo waits for it to draw, the takeover exits: its tab is back
    // at a shell, which would run the message.
    t.sys.add_process(43, "-zsh", Some("ttys007"));
    t.sys
        .set_foreground_after_sleep(super::SETTLE, "ttys007", 43);
    let p = reach(&t, &message("hi"));
    let r = runner();
    let mut said = Said::default();
    execute(&t.ctx(), &p, &Runners::only(&r), &mut said).unwrap();
    assert_eq!(r.calls(), ["launch feat"]);
    assert!(
        said.0.iter().any(|s| s
            == "the new tab is no longer taking it over, so your message was not typed into feat: type it there yourself"),
        "{:?}",
        said.0
    );
}

#[test]
fn a_new_tab_that_doesnt_take_it_over_gets_no_typing() {
    let t = T::new(true);
    t.shows("ttys003", 41, "-zsh");
    t.shows("ttys007", 42, "-zsh");
    let p = reach(&t, &message("hi"));
    let r = runner();
    let mut said = Said::default();
    execute(&t.ctx(), &p, &Runners::only(&r), &mut said).unwrap();
    assert_eq!(r.calls(), ["launch feat"]);
    assert!(
        said.0
            .iter()
            .any(|s| s.contains("your message was not typed into feat")),
        "{:?}",
        said.0
    );
}

#[test]
fn no_focus_types_into_a_takeover_tab_or_relays() {
    let t = T::new(true);
    t.shows("ttys003", 41, "claude attach 8c7538c7");
    let quiet = ResumeOpts {
        background: true,
        ..message("hi")
    };
    let p = reach(&t, &quiet);
    let r = runner();
    execute(&t.ctx(), &p, &Runners::only(&r), &mut Said::default()).unwrap();
    assert_eq!(r.calls(), ["type /dev/ttys003 hi"]);
    // Logged as typed, to its yo name.
    assert_eq!(
        delivered(&t.ctx()),
        [("feat".into(), crate::events::Via::Typed, "hi".into())]
    );

    // With none, it's relayed, to its name (only said, with dry runners).
    let t = T::new(true);
    let p = reach(&t, &quiet);
    assert!(matches!(
        &p.actions[..],
        [Action::TakeOver { background: true, relay: Some(to), .. }]
            if to.name == "feat" && to.command == "claude --permission-mode auto"
    ));
    let mut said = Said::default();
    execute(&t.ctx(), &p, &Runners::dry(), &mut said).unwrap();
    assert!(
        said.0.iter().any(|s| s == "dry relay to feat: hi"),
        "{:?}",
        said.0
    );
    // A dry run delivers nothing, so logs nothing.
    assert_eq!(delivered(&t.ctx()), []);
}

#[test]
fn a_stopped_one_is_taken_over_which_starts_it_again() {
    let t = T::new(false);
    let p = reach(&t, &message("hi"));
    assert_eq!(
        p.notes,
        [Note::Info(
            "feat is stopped: taking it over starts it again".into()
        )]
    );
    let Action::TakeOver {
        launch,
        message,
        background,
        ..
    } = &p.actions[0]
    else {
        panic!("{p:?}");
    };
    assert!(launch.argv.line().ends_with(" claude attach 8c7538c7"));
    assert_eq!(launch.record.as_ref().map(|k| k.0.as_str()), Some(KEY));
    assert_eq!(message.as_deref(), Some("hi"));
    assert!(!background);
}

#[test]
fn resuming_wakes_it_in_the_background_as_it_was() {
    let t = T::new(false);
    let c = t.ctx();
    let p = plan_resume(&c, &t.entry(), &ResumeOpts::default()).unwrap();
    let [
        Action::StartBackground {
            call: argv,
            woke: true,
            ..
        },
    ] = &p.actions[..]
    else {
        panic!("{p:?}");
    };
    // The full session id and no flags: anything else starts a copy.
    assert!(
        argv.line()
            .ends_with(&format!(" claude --bg --resume {ID}")),
        "{}",
        argv.line()
    );
    // With a message, it's taken over instead, and the message typed.
    let p = plan_resume(&c, &t.entry(), &message("hi")).unwrap();
    assert!(matches!(&p.actions[..], [Action::TakeOver { .. }]));
}

#[test]
fn its_id_is_learned_from_its_job_id() {
    let t = T::new(true);
    let c = t.ctx();
    let mut e = t.entry();
    e.record.session_id = None;
    c.ledger().write(&mut e).unwrap();
    c.learn_ids();
    assert_eq!(t.entry().record.session_id.as_deref(), Some(ID));
}

#[test]
fn listed_as_running_in_the_background_with_no_tab_missing() {
    let t = T::new(true);
    let c = t.ctx();
    let all = crate::status::statuses(
        &c,
        &[t.entry()],
        &c.live(),
        &crate::runner::Shown::default(),
    );
    assert!(!all[0].no_tab);
    assert_eq!(all[0].background.as_deref(), Some(JOB));
    assert_eq!(all[0].state_words(), "idle (background)");
}

#[test]
fn down_stops_it_through_its_harness() {
    let t = T::new(true);
    t.shows("ttys003", 41, "claude attach 8c7538c7");
    let c = t.ctx();
    let r = runner();
    let runners = Runners::only(&r);
    let (other, p) =
        crate::down::plan_down_named(&c, &runners, &t.entry(), crate::down::DownOpts::default())
            .unwrap();
    let stop = p.actions.iter().find_map(|a| match a {
        Action::StopBackground { call, detached, .. } => Some((call.line(), *detached)),
        _ => None,
    });
    let (line, detached) = stop.unwrap();
    assert!(line.ends_with(" claude stop 8c7538c7"), "{line}");
    assert!(!detached);
    // Never a signal: its supervisor would only start it again.
    assert!(
        !p.actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
    // The tab taking it over is closed with it.
    assert_eq!(other.tab, crate::down::OtherTab::Close("@3".into()));
    let lines = crate::down::describe(&other, &p);
    assert!(
        lines.contains(
            &"  stop its claude background session (idle), keeping its conversation".to_string()
        ),
        "{lines:?}"
    );
    // Running it runs the stop.
    t.sys
        .answer("sh", &["-c", &line], ok(&format!("stopped {JOB}\n")));
    let mut said = Said::default();
    execute(&c, &p, &runners, &mut said).unwrap();
    assert!(
        said.0
            .contains(&"stopped feat's claude background session".to_string()),
        "{:?}",
        said.0
    );
}

#[test]
fn a_codex_one_has_nothing_to_wake() {
    let t = T::new(false);
    let c = t.ctx();
    let mut e = t.entry();
    e.record.harness = Some("codex".into());
    e.record.background = Some(ID.into());
    c.ledger().write(&mut e).unwrap();
    // It starts again when it's taken over or sent a message.
    let p = plan_resume(&c, &t.entry(), &ResumeOpts::default()).unwrap();
    assert!(p.actions.is_empty(), "{p:?}");
    assert_eq!(
        p.notes,
        [Note::Info(
            "feat runs in the background, and starts again when it's taken over (yo feat) or sent a message (yo feat 'text')".into()
        )]
    );
}

#[test]
fn no_focus_never_types_into_a_takeover_at_a_prompt() {
    let t = T::new(true);
    t.run_as(
        &t.entry().record.worktree,
        r#""status":"waiting","waitingFor":"permission prompt""#,
    );
    t.shows("ttys003", 41, "claude attach 8c7538c7");
    let quiet = ResumeOpts {
        background: true,
        ..message("hi")
    };
    // Planned against it already: refused, nothing typed.
    let c = t.ctx();
    let e = t.entry();
    let st = crate::ledger::state_of(&e.record, &c.live());
    match plan_reach(&c, &e, st, "feat", &quiet) {
        Err(Error::Refused(m)) => assert!(
            m.starts_with("feat is waiting on you (permission prompt), so yo didn't type"),
            "{m}"
        ),
        other => panic!("{other:?}"),
    }
    // And checked again as it runs, should it have got there since.
    let t2 = T::new(true);
    t2.shows("ttys003", 41, "claude attach 8c7538c7");
    let p = reach(&t2, &quiet);
    t2.run_as(
        &t2.entry().record.worktree,
        r#""status":"waiting","waitingFor":"permission prompt""#,
    );
    let r = runner();
    let got = execute(&t2.ctx(), &p, &Runners::only(&r), &mut Said::default());
    assert!(matches!(got, Err(Error::Refused(_))), "{got:?}");
    assert!(r.calls().is_empty(), "{:?}", r.calls());
}

/// With nobody at the tab (`yo mcp`), a message yo can't tell is safe to
/// type unseen into a takeover tab is refused, when it's planned and again
/// just before typing, rather than typed with the tab brought forward.
#[test]
fn unattended_a_takeover_yo_cant_tell_is_safe_is_refused_not_focused() {
    let quiet = ResumeOpts {
        background: true,
        unattended: true,
        ..message("hi")
    };
    let refused = "yo can't tell whether feat is waiting on a prompt, so it didn't type your message: \
                   with nobody at its tab, its Enter could answer one";
    let t = T::new(true);
    let wt = t.entry().record.worktree;
    t.run_as(&wt, r#""status":"thinking-hard""#);
    t.shows("ttys003", 41, "claude attach 8c7538c7");
    let c = t.ctx();
    let e = t.entry();
    let st = crate::ledger::state_of(&e.record, &c.live());
    match plan_reach(&c, &e, st, "feat", &quiet) {
        Err(Error::Refused(m)) => assert_eq!(m, refused),
        other => panic!("{other:?}"),
    }
    // Idle: planned to be typed unseen, as for anyone.
    t.run_as(&wt, r#""status":"idle""#);
    let p = reach(&t, &quiet);
    assert!(matches!(
        &p.actions[..],
        [Action::TakeOver {
            background: true,
            unattended: true,
            ..
        }]
    ));
    // It can't tell any more by the time it types: refused then too, and
    // nothing typed or brought forward.
    t.run_as(&wt, r#""status":"thinking-hard""#);
    let r = runner();
    match execute(&t.ctx(), &p, &Runners::only(&r), &mut Said::default()) {
        Err(Error::Refused(m)) => assert_eq!(m, refused),
        other => panic!("{other:?}"),
    }
    assert!(r.calls().is_empty(), "{:?}", r.calls());
    assert_eq!(delivered(&t.ctx()), []);
}

#[test]
fn resuming_one_with_no_session_id_is_refused() {
    let t = T::new(false);
    let c = t.ctx();
    let mut e = t.entry();
    e.record.session_id = None;
    c.ledger().write(&mut e).unwrap();
    match plan_resume(&c, &t.entry(), &ResumeOpts::default()) {
        Err(Error::Refused(m)) => assert_eq!(
            m,
            "feat has no session id to resume (yo feat takes it over, which starts it again)"
        ),
        other => panic!("{other:?}"),
    }
    // A model can't come with it: it starts again as it was.
    let t = T::new(false);
    let p = plan_resume(
        &t.ctx(),
        &t.entry(),
        &ResumeOpts {
            model: Some("opus".into()),
            ..ResumeOpts::default()
        },
    )
    .unwrap();
    assert_eq!(
        p.notes,
        [Note::Warn(
            "feat runs in the background, and starts again with the model it had; --model is left out".into()
        )]
    );
}

#[test]
fn no_focus_with_no_takeover_and_no_relay_is_not_delivered() {
    let t = T::new(true);
    let p = reach(
        &t,
        &ResumeOpts {
            background: true,
            ..message("hi")
        },
    );
    // As if the relay couldn't address it (another session has its name).
    let mut p = p;
    if let Action::TakeOver { relay, .. } = &mut p.actions[0] {
        *relay = None;
    }
    match execute(&t.ctx(), &p, &Runners::dry(), &mut Said::default()) {
        Err(Error::Refused(m)) => assert!(m.contains("your message was not delivered"), "{m}"),
        other => panic!("{other:?}"),
    }
}

/// Codex's background sessions: a thread on yo's own app-server.
mod codex {
    use super::*;
    use crate::fake::FakeCodex;
    use crate::harness::{BgCall, ServerCall};
    use crate::reach::Via;
    use serde_json::json;

    const CID: &str = "01a23451-f5c0-70c3-9fa8-f40b2e9221b4";

    /// The record as a Codex background session's, and (`running`) its
    /// thread loaded on yo's server (pid 70).
    fn codex(running: bool) -> T {
        let t = T::new(false);
        let c = t.ctx();
        let mut e = t.entry();
        e.record.harness = Some("codex".into());
        e.record.session_id = Some(CID.into());
        e.record.background = Some(CID.into());
        c.ledger().write(&mut e).unwrap();
        if running {
            let fake = FakeCodex { sys: &t.sys };
            fake.running(&[(CID, 70, &e.record.worktree)]);
            fake.yo_server(70);
        }
        t
    }

    #[test]
    fn a_message_is_sent_in_your_voice_with_no_tab() {
        let t = codex(true);
        let p = reach(&t, &message("hi"));
        let [
            Action::SendBackground {
                harness,
                bg,
                command,
                message: m,
                ..
            },
        ] = &p.actions[..]
        else {
            panic!("{p:?}");
        };
        assert_eq!(
            (harness.as_str(), bg.as_str(), command.as_str(), m.as_str()),
            ("codex", CID, "codex", "hi")
        );
        assert!(p.notes.is_empty(), "{:?}", p.notes);
        // --no-focus changes nothing: no tab either way.
        let p2 = reach(
            &t,
            &ResumeOpts {
                background: true,
                ..message("hi")
            },
        );
        assert_eq!(p.actions, p2.actions);
        let mut said = Said::default();
        execute(&t.ctx(), &p, &Runners::dry(), &mut said).unwrap();
        assert_eq!(
            said.0,
            [format!("dry send to feat (codex {CID}), in your voice: hi")]
        );
    }

    #[test]
    fn its_found_by_its_id_among_the_servers_threads() {
        // Another background session on yo's server: the same process,
        // and listed first.
        let t = codex(false);
        let wt = t.entry().record.worktree;
        let other = "00000000-0000-4000-8000-000000000001";
        let fake = FakeCodex { sys: &t.sys };
        fake.running(&[(other, 70, &wt), (CID, 70, &wt)]);
        fake.yo_server(70);
        let p = reach(&t, &message("hi"));
        assert!(
            matches!(&p.actions[..], [Action::SendBackground { bg, .. }] if bg == CID),
            "{p:?}"
        );
        let p = reach(&t, &ResumeOpts::default());
        assert!(
            matches!(&p.actions[..], [Action::TakeOver { bg, .. }] if bg == CID),
            "{p:?}"
        );
    }

    #[test]
    fn a_stopped_one_is_sent_to_as_well() {
        let t = codex(false);
        let p = reach(&t, &message("hi"));
        assert!(
            matches!(&p.actions[..], [Action::SendBackground { .. }]),
            "{p:?}"
        );
        assert_eq!(
            p.notes,
            [Note::Info(
                "feat is stopped: sending to it starts it again".into()
            )]
        );
    }

    #[test]
    fn with_no_message_or_via_tab_its_taken_over() {
        let t = codex(true);
        let sock = crate::harness::codex::server::Files::new(&*t.sys).sock;
        for o in [
            ResumeOpts::default(),
            ResumeOpts {
                via: Via::Tab,
                ..message("hi")
            },
        ] {
            let p = reach(&t, &o);
            let [Action::TakeOver { launch, .. }] = &p.actions[..] else {
                panic!("{p:?}");
            };
            assert_eq!(
                launch.argv.line(),
                format!("codex --remote unix://{} resume {CID}", sock.display())
            );
        }
    }

    #[test]
    fn down_interrupts_its_turn_on_yos_server() {
        let t = codex(true);
        let c = t.ctx();
        let r = runner();
        let runners = Runners::only(&r);
        let (_, p) = crate::down::plan_down_named(
            &c,
            &runners,
            &t.entry(),
            crate::down::DownOpts::default(),
        )
        .unwrap();
        let stop = p.actions.iter().find_map(|a| match a {
            Action::StopBackground { call, detached, .. } => Some((call.clone(), *detached)),
            _ => None,
        });
        assert_eq!(
            stop,
            Some((
                BgCall::Server(ServerCall::Stop {
                    program: "codex".into(),
                    id: CID.into(),
                    ending: false,
                }),
                false
            ))
        );
        // Never a signal: the server is shared by every background session.
        assert!(
            !p.actions
                .iter()
                .any(|a| matches!(a, Action::EndSession { .. }))
        );

        // Running it interrupts its running turn on the server.
        let _l = crate::harness::codex::server::tests::running(&t.sys, t.t.path(), "0.172.0");
        t.sys.reply("thread/loaded/list", json!({"data": [CID]}));
        t.sys.reply(
            "thread/read",
            json!({"thread": {"id": CID, "turns": [{"id": "t1", "status": "inProgress"}]}}),
        );
        t.sys.reply("turn/interrupt", json!({}));
        let mut said = Said::default();
        execute(&c, &p, &runners, &mut said).unwrap();
        let interrupt = t
            .sys
            .sent()
            .into_iter()
            .find(|m| m["method"] == "turn/interrupt")
            .unwrap();
        assert_eq!(
            interrupt["params"],
            json!({"threadId": CID, "turnId": "t1"})
        );
        assert!(
            said.0
                .contains(&"stopped feat's codex background session".to_string()),
            "{:?}",
            said.0
        );
    }

    /// Its stop as `down` plans it: from inside the session or not.
    fn stop_plan(ending: bool) -> Plan {
        Plan {
            notes: Vec::new(),
            actions: vec![Action::StopBackground {
                harness: "codex".into(),
                label: "feat".into(),
                call: BgCall::Server(ServerCall::Stop {
                    program: "codex".into(),
                    id: CID.into(),
                    ending,
                }),
                detached: ending,
            }],
        }
    }

    #[test]
    fn from_inside_its_turn_is_left_to_end() {
        let t = codex(true);
        let _l = crate::harness::codex::server::tests::running(&t.sys, t.t.path(), "0.172.0");
        let r = runner();
        let mut said = Said::default();
        execute(&t.ctx(), &stop_plan(true), &Runners::only(&r), &mut said).unwrap();
        // yo is one of that turn's commands: nothing that would cut it short.
        assert!(t.sys.sent().is_empty(), "{:?}", t.sys.sent());
        assert_eq!(
            said.0,
            ["feat's codex background session stops once this turn of its ends"]
        );
    }

    #[test]
    fn a_server_that_cant_stop_it_is_a_warning() {
        let t = codex(true);
        let _l = crate::harness::codex::server::tests::running(&t.sys, t.t.path(), "0.172.0");
        t.sys.reply("thread/loaded/list", json!({"data": [CID]}));
        t.sys.reply_error("thread/read", "boom");
        let r = runner();
        let mut said = Said::default();
        // The teardown goes on: the session is the server's to stop.
        execute(&t.ctx(), &stop_plan(false), &Runners::only(&r), &mut said).unwrap();
        assert_eq!(
            said.0,
            ["couldn't stop feat's codex background session: yo's Codex server: thread/read: boom"]
        );
    }

    #[test]
    fn a_takeover_whose_server_wont_start_opens_no_tab() {
        let t = codex(false);
        let p = reach(&t, &ResumeOpts::default());
        let r = runner();
        // No server, and the one yo starts never listens (the fake).
        let e = execute(&t.ctx(), &p, &Runners::only(&r), &mut Said::default()).unwrap_err();
        assert!(
            e.to_string().starts_with("yo's Codex server didn't start"),
            "{e}"
        );
        assert!(r.calls().is_empty(), "{:?}", r.calls());
    }

    #[test]
    fn a_send_to_one_that_needs_you_says_it_still_will() {
        let t = codex(true);
        let wt = t.entry().record.worktree;
        // Working, by its rollout, with a prompt its hook logged since.
        FakeCodex { sys: &t.sys }.rollout(
            "2026/11/26",
            CID,
            &wt,
            "2026-11-26T08:00:00.000Z",
            "vscode",
            "Plucky Gary",
        );
        let c = t.ctx();
        let live = c.live();
        let l = live.iter().find(|l| l.id == CID).unwrap();
        crate::events::EventLog::new(&*t.sys, &c.paths)
            .append(&crate::events::Event {
                v: 1,
                ts: l.updated_at + 1,
                machine: crate::machine::MachineId("m".into()),
                harness: Some("codex".into()),
                session: Some(CID.into()),
                key: None,
                kind: crate::events::EventKind::NeedsInput {
                    why: "permission_prompt".into(),
                },
            })
            .unwrap();
        let p = reach(&t, &message("hi"));
        assert!(
            matches!(&p.actions[..], [Action::SendBackground { .. }]),
            "{p:?}"
        );
        assert_eq!(
            p.notes,
            [Note::Warn(
                "feat is waiting on you (permission prompt): your message goes in, and it still waits; yo feat takes it over to answer".into()
            )]
        );
    }

    #[test]
    fn sending_for_real_says_how_it_went() {
        let t = codex(true);
        let _l = crate::harness::codex::server::tests::running(&t.sys, t.t.path(), "0.172.0");
        t.sys
            .reply("thread/resume", json!({"thread": {"id": CID, "turns": []}}));
        t.sys.reply("turn/start", json!({"turn": {"id": "x"}}));
        let p = reach(&t, &message("hi"));
        let r = runner();
        let mut said = Said::default();
        execute(&t.ctx(), &p, &Runners::only(&r), &mut said).unwrap();
        assert_eq!(
            said.0,
            ["feat runs in the background: sent your message as a new turn"]
        );
        assert!(r.calls().is_empty(), "no tab: {:?}", r.calls());
        let sent = [(
            "feat".to_string(),
            crate::events::Via::Background,
            "hi".to_string(),
        )];
        assert_eq!(super::delivered(&t.ctx()), sent);

        // The server failing is a failed delivery, and isn't logged.
        t.sys.reply_error("turn/start", "boom");
        let e = execute(&t.ctx(), &p, &Runners::only(&r), &mut Said::default()).unwrap_err();
        assert_eq!(
            e.to_string(),
            "your message was not delivered to feat: yo's Codex server: turn/start: boom"
        );
        assert_eq!(super::delivered(&t.ctx()), sent);
    }
}
