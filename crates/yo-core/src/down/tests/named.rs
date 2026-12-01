//! `plan_down_named` and `children`: tearing down another session, from
//! outside it.

use std::sync::Mutex;

use super::*;
use crate::harness::Harness;
use crate::runner::{Pane, RunnerKind, Runners, Tabs};

/// Shows `tabs`, and says which tabs it closed.
struct Shows(Tabs, Mutex<Vec<String>>);

impl Shows {
    fn new(panes: &[(&str, &str, &str)]) -> Shows {
        let panes: Vec<Pane> = panes
            .iter()
            .map(|(tty, tab, title)| Pane {
                tty: (*tty).into(),
                tab: (*tab).into(),
                title: (*title).into(),
            })
            .collect();
        Shows(
            Tabs {
                ttys: panes.iter().map(|p| p.tty.clone()).collect(),
                tabs: panes.iter().map(|p| p.tab.clone()).collect(),
                panes,
            },
            Mutex::default(),
        )
    }
}

impl crate::runner::Runner for Shows {
    fn kind(&self) -> crate::runner::RunnerKind {
        crate::runner::RunnerKind::Iterm
    }
    fn launch(
        &self,
        _: &dyn crate::sys::Sys,
        _: &crate::runner::LaunchSpec,
    ) -> Result<crate::runner::Launched> {
        unreachable!()
    }
    fn focus(
        &self,
        _: &dyn crate::sys::Sys,
        _: &str,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<crate::runner::Focused> {
        unreachable!()
    }
    fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
        unreachable!("another session's tab is never closed as yo's own")
    }
    fn close_tab(&self, _: &dyn crate::sys::Sys, tab: &str) -> bool {
        self.1.lock().unwrap().push(tab.to_string());
        true
    }
    fn tabs(&self, _: &dyn crate::sys::Sys) -> Option<Tabs> {
        Some(self.0.clone())
    }
}

const KEY: &str = "src__api-worktrees__feat";

/// `running`, with a name and title on its record, and its harness saying
/// `status` (none: it doesn't say).
fn named(t: &T, status: Option<&str>) -> Entry {
    running(t);
    let mut e = t
        .ctx()
        .ledger()
        .all()
        .into_iter()
        .find(|e| e.key.0 == KEY)
        .unwrap();
    e.record.name = Some("feat".into());
    e.record.title = Some("[api] feat".into());
    t.ctx().ledger().write(&mut e).unwrap();
    let status = status
        .map(|s| format!(r#","status":"{s}""#))
        .unwrap_or_default();
    fs::write(
        t.home.join(".claude/sessions/30.json"),
        format!(
            r#"{{"pid":30,"sessionId":"s1","cwd":"{}","kind":"interactive"{status}}}"#,
            t.wt().display()
        ),
    )
    .unwrap();
    e
}

fn end_s1() -> Action {
    Action::EndSession {
        harness: "claude".into(),
        id: "s1".into(),
        pid: 30,
        after_close: false,
    }
}

#[test]
fn an_idle_session_is_ended_its_worktree_removed_and_its_tab_closed() {
    let t = T::new();
    let e = named(&t, Some("idle"));
    // yo runs in some other tab, not this session's.
    t.sys.set_env("ITERM_SESSION_ID", "w0t2p0:ME");
    let shows = Shows::new(&[("/dev/ttys009", "pty-W/40", "[api] feat")]);
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(other.name, "feat");
    assert_eq!(other.activity, Activity::Idle);
    assert_eq!(other.tab, OtherTab::Close("pty-W/40".into()));
    assert!(matches!(other.found, Found::Worktree { .. }));
    // Ended first, so nothing writes to the worktree as it goes; the tab
    // last, in case it's the one yo runs in.
    assert_eq!(
        plan.actions,
        [
            end_s1(),
            Action::RemoveWorktree {
                repo: t.home.join("src/api"),
                path: t.wt(),
                force: false
            },
            Action::PruneWorktrees {
                repo: t.home.join("src/api")
            },
            Action::DropRecord(Key(KEY.into())),
            Action::CloseTab {
                runner: RunnerKind::Iterm,
                tab: "pty-W/40".into()
            },
        ]
    );
    let run = Plan {
        notes: vec![],
        actions: vec![plan.actions[0].clone(), plan.actions[4].clone()],
    };
    execute(
        &t.ctx(),
        &run,
        &Runners::only(&shows),
        &mut Said(Vec::new()),
    )
    .unwrap();
    assert_eq!(t.sys.signals(), [(20, crate::sys::Signal::Hup)]);
    assert_eq!(*shows.1.lock().unwrap(), ["pty-W/40"]);
}

#[test]
fn a_session_is_torn_down_through_its_records_runner() {
    let t = T::new();
    let mut e = named(&t, Some("idle"));
    e.record.runner = Some(RunnerKind::Second);
    e.record.tab = Some("@3".into());
    t.ctx().ledger().write(&mut e).unwrap();
    let shows = Shows::new(&[("/dev/ttys009", "@3", "[api] feat")]);
    let runners = Runners::pair(crate::runner::Untouched, &shows);
    let (other, plan) = plan_down_named(&t.ctx(), &runners, &e, DownOpts::default()).unwrap();
    assert_eq!(other.tab, OtherTab::Close("@3".into()));
    assert_eq!(
        plan.actions.last(),
        Some(&Action::CloseTab {
            runner: RunnerKind::Second,
            tab: "@3".into()
        })
    );
    let run = Plan {
        notes: vec![],
        actions: plan.actions.last().cloned().into_iter().collect(),
    };
    execute(&t.ctx(), &run, &runners, &mut Said(Vec::new())).unwrap();
    assert_eq!(*shows.1.lock().unwrap(), ["@3"]);
}

#[test]
fn a_session_is_quit_through_its_records_runner() {
    let t = T::new();
    let mut e = codex(&t);
    e.record.runner = Some(RunnerKind::Second);
    e.record.tab = Some("@3".into());
    t.ctx().ledger().write(&mut e).unwrap();
    let types = Types::new(&t, &[("/dev/ttys020", "@3", "[api] feat")], true);
    let runners = Runners::pair(crate::runner::Untouched, &types);
    let (_, plan) = plan_down_named(&t.ctx(), &runners, &e, yes()).unwrap();
    let mut want = quit_c1(false);
    if let Action::QuitSession { runner, .. } = &mut want {
        *runner = RunnerKind::Second;
    }
    assert_eq!(plan.actions[0], want);
    let run = Plan {
        notes: vec![],
        actions: vec![plan.actions[0].clone()],
    };
    execute(&t.ctx(), &run, &runners, &mut Said(Vec::new())).unwrap();
    assert_eq!(types.typed.lock().unwrap().len(), 1);
}

#[test]
fn one_that_may_still_be_working_is_asked_about_and_refused_with_yes() {
    let t = T::new();
    let shows = Shows::new(&[("/dev/ttys009", "pty-W/40", "[api] feat")]);
    let yes = DownOpts {
        yes: true,
        discard: false,
    };
    let e = named(&t, Some("busy"));
    let (other, _) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(other.activity, Activity::Busy);
    assert!(other.activity.working());
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).map(|(o, p)| (o.found, p)),
    );
    assert_eq!(m, "refusing: feat is still working");
    // Its harness doesn't say: it may be working.
    let e = named(&t, None);
    let (other, _) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(other.activity, Activity::Unknown);
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).map(|(o, p)| (o.found, p)),
    );
    assert!(
        m.contains("can't tell whether feat is still working"),
        "{m}"
    );
    // Not running: nothing to end, and --yes is fine.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    let (other, plan) = plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).unwrap();
    assert_eq!(other.activity, Activity::NotRunning);
    assert!(!plan.actions.contains(&end_s1()));
}

#[test]
fn a_tab_is_closed_only_once_it_is_confirmed_to_be_the_sessions() {
    let t = T::new();
    let e = named(&t, Some("idle"));
    let tab = |shows: &Shows| {
        let (other, plan) =
            plan_down_named(&t.ctx(), &Runners::only(shows), &e, DownOpts::default()).unwrap();
        let closes = plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::CloseTab { .. }));
        assert_eq!(closes, matches!(other.tab, OtherTab::Close(_)));
        other.tab
    };
    let close = OtherTab::Close("pty-W/40".into());
    // By its title, or by its terminal (retitled by hand).
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys004", "pty-W/40", "[api] feat")])),
        close
    );
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys009", "pty-W/40", "other")])),
        close
    );
    // Hidden in its tab: a workgroup showing CLI, which has no title.
    assert_eq!(tab(&Shows::new(&[("/dev/ttys004", "pty-W/40", "")])), close);
    // Its terminal shown nowhere (running outside iTerm), and its old tab id
    // now another session's, with another yo title: not hidden there.
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys004", "pty-W/40", "mine")])),
        OtherTab::Unconfirmed("pty-W/40".into())
    );
    // Its terminal is in another tab: that tab id is someone else's now.
    assert_eq!(
        tab(&Shows::new(&[
            ("/dev/ttys004", "pty-W/40", "mine"),
            ("/dev/ttys009", "pty-W/41", "[api] feat"),
        ])),
        OtherTab::Unconfirmed("pty-W/40".into())
    );
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys004", "pty-W/41", "")])),
        OtherTab::NotOpen
    );
    // A runner that can't say what it shows.
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::dry(), &e, DownOpts::default()).unwrap();
    assert_eq!(other.tab, OtherTab::CantTell);
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::CloseTab { .. }))
    );

    // Not running, after iTerm restarted: its old tab id is another tab's,
    // with another title. Left open.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys004", "pty-W/40", "mine")])),
        OtherTab::Unconfirmed("pty-W/40".into())
    );
    // Ended, its tab still open at a shell: closed, by its title.
    assert_eq!(
        tab(&Shows::new(&[("/dev/ttys009", "pty-W/40", "[api] feat")])),
        close
    );
}

#[test]
fn this_session_and_a_home_are_refused() {
    let t = T::new();
    let mut e = named(&t, Some("idle"));
    let shows = Shows::new(&[]);
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s1");
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default())
            .map(|(o, p)| (o.found, p)),
    );
    assert_eq!(m, "feat is this session: run yo down without a name");
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "other");
    e.record.home = true;
    e.record.agent = Some("cindy".into());
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default())
            .map(|(o, p)| (o.found, p)),
    );
    assert!(m.starts_with("feat is cindy's home"), "{m}");
}

#[test]
fn only_a_yo_worktree_is_removed() {
    let t = T::new();
    let shows = Shows::new(&[]);
    // In place: its directory stays.
    let dir = t.home.join("src/api");
    let e = Entry {
        key: Key("id-a".into()),
        record: Record {
            worktree: dir.clone(),
            session_id: Some("a".into()),
            mode: Some(Mode::Here),
            ..Record::default()
        },
    };
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(
        other.found,
        Found::InPlace {
            dir: dir.clone(),
            key: Some(Key("id-a".into()))
        }
    );
    assert_eq!(plan.actions, [Action::DropRecord(Key("id-a".into()))]);
    // A worktree record for a directory that isn't under -worktrees, or
    // is gone: nothing on disk is touched.
    for wt in [dir, t.home.join("src/api-worktrees/gone")] {
        let e = Entry {
            key: Key("k".into()),
            record: Record {
                worktree: wt,
                session_id: Some("a".into()),
                ..Record::default()
            },
        };
        let (other, plan) =
            plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
        assert!(matches!(other.found, Found::InPlace { .. }));
        assert_eq!(plan.actions, [Action::DropRecord(Key("k".into()))]);
    }
    // Uncommitted work, with --yes: refused, as from inside.
    let t = T::new();
    let e = named(&t, Some("idle"));
    t.in_worktree(" M src/lib.rs\n");
    let yes = DownOpts {
        yes: true,
        discard: false,
    };
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).map(|(o, p)| (o.found, p)),
    );
    assert!(m.contains("uncommitted changes would be lost"), "{m}");
}

#[test]
fn children_are_the_sessions_naming_this_one_as_from() {
    let t = T::new();
    // Outside a session: no "this one".
    let m = match children(&t.ctx()) {
        Err(Error::Refused(m)) => m,
        other => panic!("{other:?}"),
    };
    assert!(m.starts_with("not inside a session"), "{m}");

    let rec = |name: &str, id: &str, from: Option<&str>| {
        t.record(
            &format!("id-{name}"),
            Record {
                worktree: t.home.join("src/api"),
                session_id: Some(id.into()),
                name: Some(name.into()),
                from: from.map(str::to_string),
                ..Record::default()
            },
        );
    };
    rec("me", "m1", None);
    rec("by-name", "c1", Some("me"));
    rec("by-id", "c2", Some("m1"));
    rec("by-harness-name", "c3", Some("sesh_1"));
    rec("someone-elses", "c4", Some("other"));
    rec("no-from", "c5", None);
    let dir = t.home.join(".claude/sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("50.json"),
        r#"{"pid":50,"sessionId":"m1","cwd":"/w","kind":"interactive","name":"sesh_1"}"#,
    )
    .unwrap();
    t.sys.add_process(50, "claude", Some("ttys020"));
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "m1");
    let mut names: Vec<String> = children(&t.ctx())
        .unwrap()
        .into_iter()
        .filter_map(|e| e.record.name)
        .collect();
    names.sort();
    assert_eq!(names, ["by-harness-name", "by-id", "by-name"]);
}

#[test]
fn a_worktree_a_session_runs_in_is_held_even_without_its_id() {
    let t = T::new();
    let shows = Shows::new(&[]);
    let yes = DownOpts {
        yes: true,
        discard: false,
    };
    // No id recorded (or another's), but claude runs in the worktree.
    let mut e = named(&t, Some("idle"));
    e.record.session_id = None;
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(other.activity, Activity::Unknown);
    assert_eq!(plan.actions[0], end_s1());
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).map(|(o, p)| (o.found, p)),
    );
    assert!(
        m.contains("can't tell whether feat is still working"),
        "{m}"
    );

    // A Codex worker with no id yet, nothing live to match: it may be at
    // its first prompt.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    e.record.harness = Some("codex".into());
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert_eq!(other.activity, Activity::Unknown);
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
    refused(plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).map(|(o, p)| (o.found, p)));
    // Claude picks its id at launch: none recorded and none live is ended.
    e.record.harness = None;
    let (other, _) = plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes).unwrap();
    assert_eq!(other.activity, Activity::NotRunning);
}

#[test]
fn children_that_may_be_working_or_would_lose_work_are_skipped() {
    let t = T::new();
    let shows = Shows::new(&[]);
    let mut e = named(&t, Some("busy"));
    e.record.from = Some("home".into());
    t.ctx().ledger().write(&mut e).unwrap();
    t.record(
        "id-home",
        Record {
            worktree: t.home.join("src/api"),
            session_id: Some("h1".into()),
            name: Some("home".into()),
            mode: Some(Mode::Here),
            ..Record::default()
        },
    );
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "h1");
    let Children { go, skipped } =
        plan_down_children(&t.ctx(), &Runners::only(&shows), DownOpts::default()).unwrap();
    assert!(go.is_empty());
    assert_eq!(
        skipped,
        [Skipped {
            name: "feat".into(),
            why: Skip::Working(None)
        }]
    );
    // Done, but dirty: skipped without --discard, torn down with it.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    t.in_worktree(" M src/lib.rs\n");
    let Children { skipped, .. } =
        plan_down_children(&t.ctx(), &Runners::only(&shows), DownOpts::default()).unwrap();
    assert_eq!(
        skipped[0].why,
        Skip::Uncommitted(vec![" M src/lib.rs".into()])
    );
    let Children { go, skipped } = plan_down_children(
        &t.ctx(),
        &Runners::only(&shows),
        DownOpts {
            yes: false,
            discard: true,
        },
    )
    .unwrap();
    assert!(skipped.is_empty());
    assert_eq!(go[0].0.name, "feat");
    assert!(go[0].1.actions.contains(&Action::RemoveWorktree {
        repo: t.home.join("src/api"),
        path: t.wt(),
        force: true,
    }));
}

#[test]
fn children_of_a_session_are_only_those_asked_for() {
    let t = T::new();
    let shows = Shows::new(&[]);
    let mut e = named(&t, Some("busy"));
    e.record.from = Some("home".into());
    t.ctx().ledger().write(&mut e).unwrap();
    let of = |only: Option<&[String]>| {
        plan_down_children_of(
            &t.ctx(),
            &Runners::only(&shows),
            "home",
            DownOpts::default(),
            only,
        )
        .unwrap()
    };
    // Working: skipped for that, asked for or not.
    for only in [None, Some(&[][..])] {
        let Children { go, skipped } = of(only);
        assert!(go.is_empty());
        assert_eq!(skipped[0].why, Skip::Working(None));
    }
    // Done: gone if asked for (or with no list), skipped if not.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    for only in [None, Some(&[KEY.to_string()][..])] {
        let Children { go, skipped } = of(only);
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(go[0].0.name, "feat");
    }
    let Children { go, skipped } = of(Some(&["other".to_string()]));
    assert!(go.is_empty());
    assert_eq!(
        skipped,
        [Skipped {
            name: "feat".into(),
            why: Skip::Refused("not in the preview".into())
        }]
    );
}

#[test]
fn started_from_matches_a_session_however_it_is_named() {
    let t = T::new();
    let rec = |name: &str, id: &str, from: Option<&str>| {
        t.record(
            &format!("id-{name}"),
            Record {
                worktree: t.home.join("src/api"),
                session_id: Some(id.into()),
                name: Some(name.into()),
                from: from.map(str::to_string),
                ..Record::default()
            },
        );
    };
    // The home: yo name "home", id m1, Claude name sesh_1 (live).
    rec("home", "m1", None);
    rec("by-name", "c1", Some("home"));
    rec("by-id", "c2", Some("m1"));
    rec("by-harness-name", "c3", Some("sesh_1"));
    rec("someone-elses", "c4", Some("other"));
    let dir = t.home.join(".claude/sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("50.json"),
        r#"{"pid":50,"sessionId":"m1","cwd":"/w","kind":"interactive","name":"sesh_1"}"#,
    )
    .unwrap();
    t.sys.add_process(50, "claude", Some("ttys020"));
    let names = |q: &str| {
        let mut v: Vec<String> = crate::session::started_from(&t.ctx(), q)
            .into_iter()
            .filter_map(|e| e.record.name)
            .collect();
        v.sort();
        v
    };
    for q in ["m1", "home", "sesh_1"] {
        assert_eq!(names(q), ["by-harness-name", "by-id", "by-name"], "{q}");
    }
    assert_eq!(names("other"), ["someone-elses"]);
}

#[test]
fn a_worktree_yo_runs_in_is_refused_whoever_else_runs_there() {
    let t = T::new();
    let shows = Shows::new(&[]);
    let refusal = "this session runs in feat's worktree: run yo down from outside it";
    let plan = |e: &Entry| {
        refused(
            plan_down_named(&t.ctx(), &Runners::only(&shows), e, DownOpts::default())
                .map(|(o, p)| (o.found, p)),
        )
    };
    // A record with no id for the worktree yo itself runs in.
    let mut e = named(&t, Some("idle"));
    e.record.session_id = None;
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s1");
    assert_eq!(plan(&e), refusal);
    // Another session in there too: still refused, and it isn't ended.
    let dir = t.home.join(".claude/sessions");
    fs::write(
        dir.join("31.json"),
        format!(
            r#"{{"pid":31,"sessionId":"s2","cwd":"{}","kind":"interactive"}}"#,
            t.wt().display()
        ),
    )
    .unwrap();
    t.sys.add_process(31, "claude", Some("ttys011"));
    assert_eq!(plan(&e), refusal);
    // The record's own session, found by its id, with yo running there as
    // a second session: refused too.
    e.record.session_id = Some("s1".into());
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s2");
    assert_eq!(plan(&e), refusal);
    // From outside the worktree, its session is ended as usual.
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "other");
    let (_, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert!(plan.actions.contains(&end_s1()));
}

/// A Codex session `feat` running in the worktree (pid 40, on
/// `/dev/ttys020`), recorded in tab `pty-W/40`. Its harness can't say
/// whether it's working.
fn codex(t: &T) -> Entry {
    t.in_worktree("");
    let mut e = Entry {
        key: Key(KEY.into()),
        record: Record {
            worktree: t.wt(),
            session_id: Some("c1".into()),
            harness: Some("codex".into()),
            name: Some("feat".into()),
            title: Some("[api] feat".into()),
            tab: Some("pty-W/40".into()),
            ..Record::default()
        },
    };
    t.ctx().ledger().write(&mut e).unwrap();
    crate::fake::FakeCodex { sys: &t.sys }.running(&[("c1", 40, &t.wt())]);
    e
}

/// [`Shows`] its tab, and types into it: Codex exits (its thread lock
/// goes) if `exits`.
struct Types {
    shows: Shows,
    found: bool,
    exits: Option<PathBuf>,
    typed: Mutex<Vec<(String, String, String)>>,
}

impl Types {
    fn new(t: &T, panes: &[(&str, &str, &str)], exits: bool) -> Types {
        Types {
            shows: Shows::new(panes),
            found: true,
            exits: exits.then(|| t.home.join(".codex/thread-writer-locks/c1.lock")),
            typed: Mutex::default(),
        }
    }
}

impl crate::runner::Runner for Types {
    fn kind(&self) -> crate::runner::RunnerKind {
        crate::runner::RunnerKind::Iterm
    }
    fn launch(
        &self,
        _: &dyn crate::sys::Sys,
        _: &crate::runner::LaunchSpec,
    ) -> Result<crate::runner::Launched> {
        unreachable!()
    }
    fn focus(
        &self,
        _: &dyn crate::sys::Sys,
        _: &str,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<crate::runner::Focused> {
        unreachable!()
    }
    fn close_own_tab(&self, _: &dyn crate::sys::Sys, _: &str, _: Option<&str>) -> bool {
        unreachable!()
    }
    fn close_tab(&self, sys: &dyn crate::sys::Sys, tab: &str) -> bool {
        self.shows.close_tab(sys, tab)
    }
    fn tabs(&self, sys: &dyn crate::sys::Sys) -> Option<Tabs> {
        self.shows.tabs(sys)
    }
    fn type_line(
        &self,
        _: &dyn crate::sys::Sys,
        tty: &str,
        clear: &str,
        line: &str,
    ) -> crate::runner::Typed {
        if !self.found {
            return crate::runner::Typed::NotFound;
        }
        self.typed
            .lock()
            .unwrap()
            .push((tty.into(), clear.into(), line.into()));
        if let Some(lock) = &self.exits {
            let _ = fs::remove_file(lock);
        }
        crate::runner::Typed::Yes
    }
}

const SHOWN: (&str, &str, &str) = ("/dev/ttys020", "pty-W/40", "[api] feat");

fn quit_c1(fallback: bool) -> Action {
    Action::QuitSession {
        runner: RunnerKind::Iterm,
        harness: "codex".into(),
        id: "c1".into(),
        pid: 40,
        tty: "/dev/ttys020".into(),
        keys: crate::harness::codex::Codex.quit_keys().unwrap(),
        fallback,
    }
}

fn yes() -> DownOpts {
    DownOpts {
        yes: true,
        discard: false,
    }
}

#[test]
fn a_session_that_cant_say_is_quit_through_its_tab_first() {
    let t = T::new();
    let e = codex(&t);
    let runner = Types::new(&t, &[SHOWN], true);
    let (other, plan) = plan_down_named(&t.ctx(), &Runners::only(&runner), &e, yes()).unwrap();
    assert_eq!(other.activity, Activity::Unknown);
    assert_eq!(other.cant_quit, None);
    // Quit before anything else, then ended (a no-op once it's quit) and
    // torn down as usual.
    assert_eq!(plan.actions[0], quit_c1(false));
    assert!(matches!(
        &plan.actions[1],
        Action::EndSession { id, pid: 40, .. } if id == "c1"
    ));
    assert_eq!(
        plan.actions.last(),
        Some(&Action::CloseTab {
            runner: RunnerKind::Iterm,
            tab: "pty-W/40".into()
        })
    );
    // Asked (no --yes), it's quit the same way, and ended if that fails.
    let (_, asked) =
        plan_down_named(&t.ctx(), &Runners::only(&runner), &e, DownOpts::default()).unwrap();
    assert_eq!(asked.actions[0], quit_c1(true));

    let mut said = Said(Vec::new());
    let run = Plan {
        notes: vec![],
        actions: plan.actions[..2].to_vec(),
    };
    execute(&t.ctx(), &run, &Runners::only(&runner), &mut said).unwrap();
    let typed = runner.typed.lock().unwrap().clone();
    let keys = crate::harness::codex::Codex.quit_keys().unwrap();
    assert_eq!(
        typed,
        [("/dev/ttys020".to_string(), keys.clear, "/quit".to_string())]
    );
    assert!(
        said.0
            .contains(&"the codex session (pid 40) exited".to_string()),
        "{:?}",
        said.0
    );
    // It exited by itself: no signal.
    assert!(t.sys.signals().is_empty());
}

#[test]
fn the_codex_quit_empties_the_input_box_before_quit() {
    let keys = crate::harness::codex::Codex.quit_keys().unwrap();
    assert_eq!(keys.line, "/quit");
    // ctrl-k then ctrl-u, and nothing else: never ctrl-c, which quits an
    // empty box (sending /quit to the shell) and interrupts a turn.
    let (k, u) = keys.clear.split_at(keys.clear.len() / 2);
    assert!(!k.is_empty() && k.chars().all(|c| c == '\u{0b}'));
    assert!(u.len() == k.len() && u.chars().all(|c| c == '\u{15}'));
}

#[test]
fn with_yes_one_yo_cant_reach_to_quit_is_refused_saying_why() {
    let t = T::new();
    let e = codex(&t);
    let cases: Vec<(Runners<'_>, &str)> = vec![
        (
            Runners::only(Types::new(&t, &[("/dev/ttys004", "pty-W/41", "")], false)),
            "its recorded tab isn't open",
        ),
        (
            Runners::only(Types::new(
                &t,
                &[("/dev/ttys004", "pty-W/40", "mine")],
                false,
            )),
            "its recorded tab no longer shows it",
        ),
        // Hidden in its tab, which shows its CLI peer: typing would go to
        // the shell.
        (
            Runners::only(Types::new(&t, &[("/dev/ttys004", "pty-W/40", "")], false)),
            "its tab is showing something else",
        ),
        (Runners::dry(), "yo can't see iTerm2's tabs"),
    ];
    for (runner, why) in &cases {
        let m = refused(plan_down_named(&t.ctx(), runner, &e, yes()).map(|(o, p)| (o.found, p)));
        assert!(
            m.starts_with(
                "refusing: yo can't tell whether feat is still working, and can't quit it: "
            ),
            "{m}"
        );
        assert!(m.contains(why), "{why}: {m}");
        // Asked instead: it's ended, as before, and says why not quit.
        let (other, plan) = plan_down_named(&t.ctx(), runner, &e, DownOpts::default()).unwrap();
        assert!(other.cant_quit.as_deref().is_some_and(|c| c.contains(why)));
        assert!(matches!(plan.actions[0], Action::EndSession { .. }));
    }
    // No tab recorded.
    let mut e = e;
    e.record.tab = None;
    let m = refused(
        plan_down_named(
            &t.ctx(),
            &Runners::only(Types::new(&t, &[SHOWN], false)),
            &e,
            yes(),
        )
        .map(|(o, p)| (o.found, p)),
    );
    assert!(m.contains("no tab is recorded for it"), "{m}");
    // A harness yo doesn't type into (Claude, found only by its worktree).
    let e = named(&t, Some("idle"));
    let mut e2 = e.clone();
    e2.record.session_id = None;
    let shows = Shows::new(&[("/dev/ttys009", "pty-W/40", "[api] feat")]);
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e2, yes()).map(|(o, p)| (o.found, p)),
    );
    assert!(m.contains("yo has no way to quit a claude session"), "{m}");
}

#[test]
fn a_quit_that_fails_stops_the_teardown_unless_a_person_said_go_on() {
    let t = T::new();
    let e = codex(&t);
    // Typed, but it doesn't exit (a dialog, or a draft too long to clear).
    let stays = Types::new(&t, &[SHOWN], false);
    let (_, plan) = plan_down_named(&t.ctx(), &Runners::only(&stays), &e, yes()).unwrap();
    let err = execute(
        &t.ctx(),
        &plan,
        &Runners::only(&stays),
        &mut Said(Vec::new()),
    )
    .unwrap_err();
    let Error::Refused(m) = err else {
        panic!("{err:?}")
    };
    assert!(m.contains("still running 10s after /quit"), "{m}");
    assert!(m.contains("Nothing was torn down"), "{m}");
    assert!(t.ctx().ledger().all().iter().any(|e| e.key.0 == KEY));
    assert!(stays.shows.1.lock().unwrap().is_empty());
    assert!(t.sys.signals().is_empty());
    // Not on that terminal any more.
    let mut gone = Types::new(&t, &[SHOWN], false);
    gone.found = false;
    let err = execute(
        &t.ctx(),
        &plan,
        &Runners::only(&gone),
        &mut Said(Vec::new()),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("couldn't find its terminal"),
        "{err}"
    );
    // Asked, and told yes: it says so, and goes on to end it.
    let mut said = Said(Vec::new());
    let run = Plan {
        notes: vec![],
        actions: vec![quit_c1(true)],
    };
    execute(&t.ctx(), &run, &Runners::only(&stays), &mut said).unwrap();
    assert!(
        said.0.iter().any(|s| s.contains("ending it instead")),
        "{:?}",
        said.0
    );
}

#[test]
fn children_yo_cant_tell_about_are_quit_or_skipped_saying_why() {
    let t = T::new();
    let mut e = codex(&t);
    e.record.from = Some("home".into());
    t.ctx().ledger().write(&mut e).unwrap();
    t.record(
        "id-home",
        Record {
            worktree: t.home.join("src/api"),
            session_id: Some("h1".into()),
            name: Some("home".into()),
            mode: Some(Mode::Here),
            ..Record::default()
        },
    );
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "h1");
    let reach = Types::new(&t, &[SHOWN], true);
    let Children { go, skipped } =
        plan_down_children(&t.ctx(), &Runners::only(&reach), yes()).unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(go[0].1.actions[0], quit_c1(false));
    // Without --yes, the person answers for the lot.
    let Children { go, .. } =
        plan_down_children(&t.ctx(), &Runners::only(&reach), DownOpts::default()).unwrap();
    assert_eq!(go[0].1.actions[0], quit_c1(true));
    // Its tab not open: skipped, and why.
    let away = Types::new(&t, &[("/dev/ttys004", "pty-W/41", "")], false);
    let Children { go, skipped } =
        plan_down_children(&t.ctx(), &Runners::only(&away), yes()).unwrap();
    assert!(go.is_empty());
    assert_eq!(
        skipped[0].why,
        Skip::Working(Some("its recorded tab isn't open".into()))
    );
}

#[test]
fn nothing_is_typed_once_the_session_has_left_its_terminal() {
    let t = T::new();
    let e = codex(&t);
    let runner = Types::new(&t, &[SHOWN], false);
    let (_, plan) = plan_down_named(&t.ctx(), &Runners::only(&runner), &e, yes()).unwrap();
    let quit = Plan {
        notes: vec![],
        actions: vec![plan.actions[0].clone()],
    };
    // Its terminal now another process's (the tty reused): refused, and
    // nothing typed into it.
    t.sys.add_process(40, "codex", Some("ttys030"));
    let err = execute(
        &t.ctx(),
        &quit,
        &Runners::only(&runner),
        &mut Said(Vec::new()),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("no longer on /dev/ttys020"),
        "{err}"
    );
    // Ended between planning and now (while a prompt waited): it says so,
    // types nothing, and the teardown goes on.
    fs::remove_file(t.home.join(".codex/thread-writer-locks/c1.lock")).unwrap();
    let mut said = Said(Vec::new());
    execute(&t.ctx(), &quit, &Runners::only(&runner), &mut said).unwrap();
    assert!(
        said.0
            .contains(&"the codex session (pid 40) has already exited".to_string()),
        "{:?}",
        said.0
    );
    assert!(runner.typed.lock().unwrap().is_empty());
}

/// The Codex session `c1`, held by the shared daemon instead of a TUI.
fn in_daemon(t: &T) -> Entry {
    let e = codex(t);
    let fake = crate::fake::FakeCodex { sys: &t.sys };
    fake.daemon(40);
    fake.rollout(
        "2026/11/26",
        "c1",
        &t.wt(),
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    e
}

#[test]
fn a_session_in_a_shared_daemon_is_left_running() {
    let t = T::new();
    let e = in_daemon(&t);
    let shows = Shows::new(&[]);
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&shows), &e, DownOpts::default()).unwrap();
    assert!(other.shared);
    // Its rollout has a turn going.
    assert_eq!(other.activity, Activity::Busy);
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. } | Action::QuitSession { .. })),
        "{:?}",
        plan.actions
    );
    assert!(
        matches!(&plan.notes[..], [Note::Warn(w)] if w.contains("leaves it running")),
        "{:?}",
        plan.notes
    );
    match plan_down_named(&t.ctx(), &Runners::only(&shows), &e, yes()) {
        Err(Error::Refused(m)) => assert!(m.contains("shared with other sessions"), "{m}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// `codex(t)` with a rollout whose last turn is done (`idle`) or going.
fn codex_saying(t: &T, idle: bool) -> Entry {
    let e = codex(t);
    let f = crate::fake::FakeCodex { sys: &t.sys }.rollout(
        "2026/11/26",
        "c1",
        &t.wt(),
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    if idle {
        let mut text = fs::read_to_string(&f).unwrap();
        text.push_str(
            r#"{"timestamp":"2026-11-27T03:54:00Z","type":"event_msg","payload":{"type":"task_complete"}}"#,
        );
        text.push('\n');
        fs::write(&f, text).unwrap();
    }
    e
}

#[test]
fn a_codex_session_that_says_it_is_idle_is_still_quit_by_typing() {
    let t = T::new();
    let e = codex_saying(&t, true);
    let runner = Types::new(&t, &[SHOWN], true);
    let (other, plan) = plan_down_named(&t.ctx(), &Runners::only(&runner), &e, yes()).unwrap();
    assert_eq!(other.activity, Activity::Idle);
    assert_eq!(plan.actions[0], quit_c1(false));
    // Where yo can't type into it, it's ended instead, as a Claude one is:
    // idle, so --yes doesn't refuse.
    let away = Types::new(&t, &[("/dev/ttys004", "pty-W/41", "")], false);
    let (other, plan) = plan_down_named(&t.ctx(), &Runners::only(&away), &e, yes()).unwrap();
    assert_eq!(other.cant_quit, None);
    assert!(matches!(plan.actions[0], Action::EndSession { .. }));
}

#[test]
fn a_codex_session_that_says_it_is_working_is_refused_with_yes() {
    let t = T::new();
    let e = codex_saying(&t, false);
    let runner = Types::new(&t, &[SHOWN], true);
    let m = refused(
        plan_down_named(&t.ctx(), &Runners::only(&runner), &e, yes()).map(|(o, p)| (o.found, p)),
    );
    assert_eq!(m, "refusing: feat is still working");
    // Asked instead, it's quit by typing.
    let (other, plan) =
        plan_down_named(&t.ctx(), &Runners::only(&runner), &e, DownOpts::default()).unwrap();
    assert_eq!(other.activity, Activity::Busy);
    assert_eq!(plan.actions[0], quit_c1(true));
}
