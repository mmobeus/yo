//! `plan_down`'s refusals and plans, on the fake; and one teardown against
//! a real git worktree.

use std::fs;
use std::sync::Arc;

use super::*;
use crate::fake::{FakeSys, TempDir, ok};
use crate::ledger::Record;
use crate::plan::execute;
use crate::realgit::{GitSys, Said, add_submodule, run, run_sub};
use crate::runner::{OwnPane, RunnerKind, Runners};

struct T {
    _dir: TempDir,
    home: PathBuf,
    sys: Arc<FakeSys>,
}

impl T {
    fn new() -> T {
        let dir = TempDir::new().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir_all(home.join("src/api/.git")).unwrap();
        fs::create_dir_all(home.join("src/api-worktrees/feat")).unwrap();
        let cfg = home.join("c.json");
        fs::write(
            &cfg,
            format!(
                r#"{{"repos": {{"api": {{"path": "{}/src/api"}}}}}}"#,
                home.display()
            ),
        )
        .unwrap();
        let sys = Arc::new(FakeSys::new(&home));
        sys.set_env("YO_CONFIG", &cfg.to_string_lossy());
        T {
            _dir: dir,
            home,
            sys,
        }
    }

    fn wt(&self) -> PathBuf {
        self.home.join("src/api-worktrees/feat")
    }

    fn git(&self, dir: &Path, args: &[&str], out: &str) {
        let d = dir.display().to_string();
        let mut a = vec!["-C", d.as_str()];
        a.extend_from_slice(args);
        self.sys.answer("git", &a, ok(out));
    }

    /// The worktree's git, as `plan_down` asks it.
    fn in_worktree(&self, dirty: &str) {
        let wt = self.wt();
        let w = wt.display().to_string();
        self.git(&wt, &["rev-parse", "--show-toplevel"], &w);
        self.git(
            &wt,
            &["rev-parse", "--git-common-dir"],
            &format!("{}/src/api/.git", self.home.display()),
        );
        self.git(&wt, &["rev-parse", "--abbrev-ref", "HEAD"], "feat");
        self.git(&wt, &["status", "--porcelain"], dirty);
        self.git(
            &wt,
            &["log", "--oneline", "origin/main..HEAD"],
            "abc1 work\n",
        );
    }

    fn ctx(&self) -> Ctx {
        Ctx::load(self.sys.clone(), &self.home).unwrap()
    }

    fn record(&self, key: &str, r: Record) {
        let mut e = Entry {
            key: Key(key.into()),
            record: r,
        };
        self.ctx().ledger().write(&mut e).unwrap();
    }
}

fn refused(r: Result<(Found, Plan)>) -> String {
    match r {
        Err(Error::Refused(m)) => m,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_worktree_is_removed_its_branch_kept() {
    let t = T::new();
    t.in_worktree("");
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:UUID");
    let (found, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert_eq!(
        found,
        Found::Worktree {
            repo: "api".into(),
            worktree: t.wt(),
            branch: "feat".into(),
            dirty: vec![],
            unpushed: vec!["abc1 work".into()],
            base: "origin/main".into(),
        }
    );
    assert_eq!(
        plan.actions,
        [
            Action::RemoveWorktree {
                repo: t.home.join("src/api"),
                path: t.wt(),
                force: false
            },
            Action::PruneWorktrees {
                repo: t.home.join("src/api")
            },
            Action::DropRecord(Key("src__api-worktrees__feat".into())),
            Action::CloseOwnTab {
                pane: Some(OwnPane {
                    runner: RunnerKind::Iterm,
                    id: "w0t1p0:UUID".into(),
                }),
                tab: None,
            },
        ]
    );
}

#[test]
fn uncommitted_work_needs_discard_with_yes() {
    let t = T::new();
    t.in_worktree(" M f\n?? new\n");
    let m = refused(plan_down(
        &t.ctx(),
        &Runners::dry(),
        &t.wt(),
        DownOpts {
            yes: true,
            discard: false,
        },
    ));
    assert!(
        m.starts_with(
            "refusing: these uncommitted changes would be lost:\n         M f\n        ?? new\n"
        ),
        "{m}"
    );
    // Asked (no --yes), or --discard: it plans a forced removal, shown first.
    for o in [
        DownOpts::default(),
        DownOpts {
            yes: true,
            discard: true,
        },
    ] {
        let (found, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), o).unwrap();
        assert!(matches!(found, Found::Worktree { dirty, .. } if dirty.len() == 2));
        assert!(matches!(
            plan.actions[0],
            Action::RemoveWorktree { force: true, .. }
        ));
    }
}

#[test]
fn an_agents_home_is_refused() {
    let t = T::new();
    t.in_worktree("");
    t.record(
        "h",
        Record {
            worktree: t.wt(),
            home: true,
            agent: Some("cindy".into()),
            ..Record::default()
        },
    );
    let m = refused(plan_down(
        &t.ctx(),
        &Runners::dry(),
        &t.wt(),
        DownOpts {
            yes: true,
            discard: true,
        },
    ));
    assert!(m.starts_with("this is cindy's home checkout"), "{m}");
}

#[test]
fn an_unknown_repo_is_refused() {
    let t = T::new();
    let other = t.home.join("x-worktrees/w");
    fs::create_dir_all(&other).unwrap();
    t.git(
        &other,
        &["rev-parse", "--show-toplevel"],
        &other.display().to_string(),
    );
    let m = refused(plan_down(
        &t.ctx(),
        &Runners::dry(),
        &other,
        DownOpts::default(),
    ));
    assert_eq!(m, "couldn't identify the repo from its remotes");
}

#[test]
fn in_place_touches_nothing_on_disk() {
    let t = T::new();
    let dir = t.home.join("src/api");
    // Not a yo worktree: only its record and the tab.
    let (found, plan) = plan_down(&t.ctx(), &Runners::dry(), &dir, DownOpts::default()).unwrap();
    assert_eq!(
        found,
        Found::InPlace {
            dir: dir.clone(),
            key: None
        }
    );
    assert_eq!(
        plan.actions,
        [Action::CloseOwnTab {
            pane: None,
            tab: None
        }]
    );

    // The one in-place record holding the directory.
    t.record(
        "id-a",
        Record {
            worktree: dir.clone(),
            session_id: Some("a".into()),
            mode: Some(Mode::Here),
            ..Record::default()
        },
    );
    let (found, _) = plan_down(
        &t.ctx(),
        &Runners::dry(),
        &dir.join("sub"),
        DownOpts::default(),
    )
    .unwrap();
    assert!(matches!(found, Found::InPlace { key: Some(Key(k)), .. } if k == "id-a"));
    // Two there: neither, unless something picks one.
    t.record(
        "id-b",
        Record {
            worktree: dir.clone(),
            session_id: Some("b".into()),
            mode: Some(Mode::Here),
            ..Record::default()
        },
    );
    // Two there, and nothing to pick one: refused, tab left open (#52).
    let m = refused(plan_down(
        &t.ctx(),
        &Runners::dry(),
        &dir,
        DownOpts::default(),
    ));
    assert_eq!(
        m,
        "refusing: yo can't tell which of the sessions in place here is this one:\n        id-a\n        id-b\n    Run yo down from the session's own tab, or yo forget the one to drop."
    );
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "b");
    let (found, plan) = plan_down(&t.ctx(), &Runners::dry(), &dir, DownOpts::default()).unwrap();
    assert!(matches!(found, Found::InPlace { key: Some(Key(k)), .. } if k == "id-b"));
    assert_eq!(plan.actions[0], Action::DropRecord(Key("id-b".into())));
    // YO_SESSION_KEY names it outright.
    t.sys.set_env("YO_SESSION_KEY", "id-a");
    let (found, _) = plan_down(&t.ctx(), &Runners::dry(), &dir, DownOpts::default()).unwrap();
    assert!(matches!(found, Found::InPlace { key: Some(Key(k)), .. } if k == "id-a"));
}

#[test]
fn planning_runs_nothing_that_changes() {
    let t = T::new();
    t.in_worktree(" M f\n");
    let _ = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default());
    for c in t.sys.calls() {
        let sub = c.args.get(2).map(String::as_str);
        assert!(
            matches!(
                sub,
                Some(
                    "rev-parse"
                        | "status"
                        | "log"
                        | "remote"
                        | "symbolic-ref"
                        | "show-ref"
                        | "ls-files"
                        | "rev-list"
                )
            ),
            "planning ran {:?}",
            c.args
        );
    }
}

/// A clone, its origin and two worktrees, all real; the fake's `HOME` and
/// environment, with real git.
#[test]
fn a_teardown_against_real_git() {
    let dir = TempDir::new().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let origin = home.join("origin.git");
    let clone = home.join("src/api");
    fs::create_dir_all(&clone).unwrap();
    run(&home, &["init", "-q", "--bare", &origin.to_string_lossy()]);
    run(&clone, &["init", "-q"]);
    run(
        &clone,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    run(&clone, &["commit", "-q", "--allow-empty", "-m", "init"]);
    run(&clone, &["push", "-q", "origin", "HEAD:main"]);
    run(&clone, &["fetch", "-q", "origin"]);
    let wt = |n: &str| home.join("src/api-worktrees").join(n);
    for n in ["feat", "late"] {
        run(
            &clone,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                n,
                &wt(n).to_string_lossy(),
                "origin/main",
            ],
        );
    }
    fs::write(wt("feat").join("f"), "x").unwrap();
    run(&wt("feat"), &["add", "f"]);
    run(&wt("feat"), &["commit", "-q", "-m", "work"]);

    let cfg = home.join("c.json");
    fs::write(
        &cfg,
        format!(
            r#"{{"repos": {{"api": {{"path": "{}"}}}}}}"#,
            clone.display()
        ),
    )
    .unwrap();
    let fake = FakeSys::new(&home);
    fake.set_env("YO_CONFIG", &cfg.to_string_lossy());
    let ctx = Ctx::load(Arc::new(GitSys(fake)), &home).unwrap();
    for n in ["feat", "late"] {
        let mut e = Entry {
            key: Key::for_worktree(&home, &wt(n)),
            record: Record {
                worktree: wt(n),
                name: Some(n.into()),
                session_id: Some(format!("id-{n}")),
                ..Record::default()
            },
        };
        ctx.ledger().write(&mut e).unwrap();
    }
    let yes = DownOpts {
        yes: true,
        discard: false,
    };
    let recorded = |n: &str| {
        ctx.ledger()
            .get(&wt(n).to_string_lossy())
            .unwrap()
            .is_some()
    };

    // Clean, with a commit not pushed: the worktree goes, its branch (and
    // the commit) stays, and only its own record is dropped.
    let (found, plan) = plan_down(&ctx, &Runners::dry(), &wt("feat"), yes).unwrap();
    assert!(
        matches!(&found, Found::Worktree { dirty, unpushed, .. } if dirty.is_empty() && unpushed.len() == 1),
        "{found:?}"
    );
    execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new())).unwrap();
    assert!(!wt("feat").exists());
    assert!(run(&clone, &["branch", "--list", "feat"]).contains("feat"));
    assert!(!run(&clone, &["worktree", "list"]).contains("api-worktrees/feat"));
    assert!(!recorded("feat"));
    assert!(recorded("late"));

    // Clean when planned, dirty by the time it runs: the plan didn't ask
    // for --force, so git refuses and everything stays, the record too.
    let (_, plan) = plan_down(&ctx, &Runners::dry(), &wt("late"), yes).unwrap();
    assert!(plan.actions.contains(&Action::RemoveWorktree {
        repo: clone.clone(),
        path: wt("late"),
        force: false,
    }));
    fs::write(wt("late").join("new"), "x").unwrap();
    assert!(execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new())).is_err());
    assert!(wt("late").join("new").is_file());
    assert!(recorded("late"));
}

/// Worktrees with a checked-out submodule, all real: git removes one only
/// forced, so yo checks the submodule itself first, and forces only when
/// nothing in it would be lost.
#[test]
fn a_worktree_with_a_submodule_against_real_git() {
    let dir = TempDir::new().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let origin = home.join("origin.git");
    let clone = home.join("src/api");
    fs::create_dir_all(&clone).unwrap();
    run(&home, &["init", "-q", "--bare", &origin.to_string_lossy()]);
    run(&clone, &["init", "-q"]);
    run(
        &clone,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    run(&clone, &["commit", "-q", "--allow-empty", "-m", "init"]);
    run(&clone, &["push", "-q", "origin", "HEAD:main"]);
    add_submodule(&home, &clone);
    let wt = |n: &str| home.join("src/api-worktrees").join(n);
    for n in ["clean", "hidden", "commit", "deinit", "untracked", "late"] {
        run(
            &clone,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                n,
                &wt(n).to_string_lossy(),
                "origin/main",
            ],
        );
        run_sub(&wt(n), &["submodule", "update", "-q", "--init"]);
    }
    // A change git's own status of the worktree doesn't show (config for
    // that worktree alone), and the submodule's own status hides untracked
    // files.
    run(&clone, &["config", "extensions.worktreeConfig", "true"]);
    run(
        &wt("hidden"),
        &["config", "--worktree", "submodule.sub.ignore", "dirty"],
    );
    run(
        &wt("hidden").join("sub"),
        &["config", "status.showUntrackedFiles", "no"],
    );
    fs::write(wt("hidden").join("sub/f"), "x").unwrap();
    assert_eq!(run(&wt("hidden"), &["status", "--porcelain"]), "");
    assert_eq!(
        run(&wt("hidden").join("sub"), &["status", "--porcelain"]),
        ""
    );
    // A commit only the submodule's repository, under the worktree's git
    // dir, has: left behind, as `git submodule update` would, so the
    // worktree's own status is clean; and the same in a submodule no longer
    // checked out.
    for n in ["commit", "deinit"] {
        let sub = wt(n).join("sub");
        run(&sub, &["commit", "-q", "--allow-empty", "-m", "c"]);
        run(&sub, &["checkout", "-q", "HEAD~1"]);
    }
    run(&wt("deinit"), &["submodule", "deinit", "-q", "sub"]);
    for n in ["commit", "deinit"] {
        assert_eq!(run(&wt(n), &["status", "--porcelain"]), "");
    }
    // An untracked file the worktree's own status hides: planning (with
    // git's status) doesn't see it, so the check right before forcing must.
    run(
        &wt("untracked"),
        &["config", "--worktree", "status.showUntrackedFiles", "no"],
    );
    fs::write(wt("untracked").join("top"), "x").unwrap();
    assert_eq!(run(&wt("untracked"), &["status", "--porcelain"]), "");

    let cfg = home.join("c.json");
    fs::write(
        &cfg,
        format!(
            r#"{{"repos": {{"api": {{"path": "{}"}}}}}}"#,
            clone.display()
        ),
    )
    .unwrap();
    let fake = FakeSys::new(&home);
    fake.set_env("YO_CONFIG", &cfg.to_string_lossy());
    let ctx = Ctx::load(Arc::new(GitSys(fake)), &home).unwrap();
    let yes = DownOpts {
        yes: true,
        discard: false,
    };

    // Clean, submodule and all: removed, though git alone refuses it.
    let (found, plan) = plan_down(&ctx, &Runners::dry(), &wt("clean"), yes).unwrap();
    assert!(
        matches!(&found, Found::Worktree { dirty, .. } if dirty.is_empty()),
        "{found:?}"
    );
    execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new())).unwrap();
    assert!(!wt("clean").exists());
    assert!(run(&clone, &["branch", "--list", "clean"]).contains("clean"));

    // Work only in the submodule: refused with --yes, naming it.
    let m = refused(plan_down(&ctx, &Runners::dry(), &wt("hidden"), yes));
    assert!(m.contains("\n        sub: ?? f\n"), "{m}");
    // The submodule's commit is all there is to lose.
    for n in ["commit", "deinit"] {
        let m = refused(plan_down(&ctx, &Runners::dry(), &wt(n), yes));
        assert!(
            m.contains("lost:\n        sub: 1 commit on no remote\n    Commit"),
            "{n}: {m}"
        );
    }
    // --discard loses it, as asked.
    let discard = DownOpts {
        yes: true,
        discard: true,
    };
    let (_, plan) = plan_down(&ctx, &Runners::dry(), &wt("commit"), discard).unwrap();
    execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new())).unwrap();
    assert!(!wt("commit").exists());

    let (_, plan) = plan_down(&ctx, &Runners::dry(), &wt("untracked"), yes).unwrap();
    let err = execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new()))
        .unwrap_err()
        .to_string();
    assert!(err.contains("?? top"), "{err}");
    assert!(wt("untracked").join("top").is_file());

    // Clean when planned, a change in the submodule by the time it runs:
    // kept, and said why.
    let (_, plan) = plan_down(&ctx, &Runners::dry(), &wt("late"), yes).unwrap();
    fs::write(wt("late").join("sub/new"), "x").unwrap();
    let err = execute(&ctx, &plan, &Runners::dry(), &mut Said(Vec::new()))
        .unwrap_err()
        .to_string();
    assert!(err.contains("sub: ?? new"), "{err}");
    assert!(wt("late").join("sub/new").is_file());
}

/// The worktree's record, with session `s1` running in it as pid 30 (under
/// its shell, 20), in tab `pty-W/40`.
fn running(t: &T) {
    t.in_worktree("");
    t.record(
        "src__api-worktrees__feat",
        Record {
            worktree: t.wt(),
            session_id: Some("s1".into()),
            tab: Some("pty-W/40".into()),
            ..Record::default()
        },
    );
    let dir = t.home.join(".claude/sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("30.json"),
        format!(
            r#"{{"pid":30,"sessionId":"s1","cwd":"{}","kind":"interactive"}}"#,
            t.wt().display()
        ),
    )
    .unwrap();
    t.sys.add_process(20, "-zsh", Some("ttys009"));
    t.sys.add_child(30, "claude", Some("ttys009"), 20);
}

/// Ends sessions for real (on the fake), says what it closed, and runs in
/// tab `pty-W/40`.
#[derive(Default)]
struct Closer(std::sync::Mutex<Vec<(String, Option<String>)>>);

/// The same, run in another tab.
#[derive(Default)]
struct Elsewhere;

impl crate::runner::Runner for Closer {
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
    fn close_own_tab(&self, _: &dyn crate::sys::Sys, session: &str, tab: Option<&str>) -> bool {
        self.0
            .lock()
            .unwrap()
            .push((session.to_string(), tab.map(str::to_string)));
        true
    }
    fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
        unreachable!()
    }
    fn own_tab(&self, _: &dyn crate::sys::Sys, session: &str) -> Option<String> {
        (session == "w0t1p0:CLI").then(|| "pty-W/40".into())
    }
}

#[test]
fn from_a_shell_its_session_is_ended_before_the_tab_closes() {
    // `yo down` in the tab's CLI: a workgroup tab closed while it shows CLI
    // leaves the chat running (#35).
    let t = T::new();
    running(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");
    let (_, plan) = plan_down(
        &t.ctx(),
        &Runners::only(Closer::default()),
        &t.wt(),
        DownOpts::default(),
    )
    .unwrap();
    assert_eq!(
        plan.actions[3..],
        [
            Action::EndSession {
                harness: "claude".into(),
                id: "s1".into(),
                pid: 30,
                after_close: None,
            },
            Action::CloseOwnTab {
                pane: Some(OwnPane {
                    runner: RunnerKind::Iterm,
                    id: "w0t1p0:CLI".into(),
                }),
                tab: None,
            },
        ]
    );
    let run: Plan = Plan {
        notes: vec![],
        actions: plan.actions[3..].to_vec(),
    };
    let closer = Closer::default();
    let mut said = Said(Vec::new());
    execute(&t.ctx(), &run, &Runners::only(&closer), &mut said).unwrap();
    // Its shell hung up, which takes claude with it; then the tab.
    assert_eq!(t.sys.signals(), [(20, crate::sys::Signal::Hup)]);
    assert_eq!(said.0, ["ended the claude session (pid 30)"]);
    assert_eq!(
        *closer.0.lock().unwrap(),
        [("w0t1p0:CLI".to_string(), None)]
    );
}

/// `running`, on the second runner, in its tab `@3`.
fn running_on_second(t: &T) {
    running(t);
    t.record(
        "src__api-worktrees__feat",
        Record {
            worktree: t.wt(),
            session_id: Some("s1".into()),
            runner: Some(RunnerKind::Second),
            tab: Some("@3".into()),
            ..Record::default()
        },
    );
}

#[test]
fn from_inside_it_its_tab_is_closed_through_its_own_runner() {
    let t = T::new();
    running_on_second(&t);
    t.sys.set_env("YO_TEST_SECOND_PANE", "%5");
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s1");
    let second = crate::runner::Recorder::default();
    let runners = Runners::pair(crate::runner::Untouched, &second);
    let (_, plan) = plan_down(&t.ctx(), &runners, &t.wt(), DownOpts::default()).unwrap();
    let close = plan.actions.last().unwrap().clone();
    assert_eq!(
        close,
        Action::CloseOwnTab {
            pane: Some(OwnPane {
                runner: RunnerKind::Second,
                id: "%5".into(),
            }),
            tab: Some("@3".into()),
        }
    );
    let run = Plan {
        notes: vec![],
        actions: vec![close],
    };
    execute(&t.ctx(), &run, &runners, &mut Said(Vec::new())).unwrap();
    assert_eq!(second.calls(), [r#"close own %5 Some("@3")"#]);
    // In another runner's pane (it wins, listed first), the recorded tab
    // isn't one that runner gave: only its own pane is closed.
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CHAT");
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert_eq!(
        plan.actions.last(),
        Some(&Action::CloseOwnTab {
            pane: Some(OwnPane {
                runner: RunnerKind::Iterm,
                id: "w0t1p0:CHAT".into(),
            }),
            tab: None,
        })
    );
}

#[test]
fn from_a_shell_its_tab_is_matched_through_its_own_runner() {
    // Its recorded tab is the one the pane's runner says yo runs in: ended.
    let t = T::new();
    running_on_second(&t);
    t.sys.set_env("YO_TEST_SECOND_PANE", "%5");
    let second = crate::runner::Recorder::default();
    let runners = Runners::pair(crate::runner::Untouched, &second);
    let (_, plan) = plan_down(&t.ctx(), &runners, &t.wt(), DownOpts::default()).unwrap();
    assert!(
        plan.actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { pid: 30, .. }))
    );
    // From an iTerm pane, its tab can't be told to be this one: left running.
    let t = T::new();
    running_on_second(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
}

#[test]
fn from_inside_it_a_detached_helper_ends_it_after_the_close() {
    let t = T::new();
    running(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CHAT");
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s1");
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert_eq!(
        plan.actions[3..],
        [
            Action::EndSession {
                harness: "claude".into(),
                id: "s1".into(),
                pid: 30,
                after_close: Some(RunnerKind::Iterm),
            },
            // By its recorded tab too: shown CLI, iTerm doesn't list the chat.
            Action::CloseOwnTab {
                pane: Some(OwnPane {
                    runner: RunnerKind::Iterm,
                    id: "w0t1p0:CHAT".into(),
                }),
                tab: Some("pty-W/40".into()),
            },
        ]
    );
    let run: Plan = Plan {
        notes: vec![],
        actions: plan.actions[3..].to_vec(),
    };
    execute(
        &t.ctx(),
        &run,
        &Runners::only(Closer::default()),
        &mut Said(Vec::new()),
    )
    .unwrap();
    assert!(t.sys.signals().is_empty());
    let sp = t.sys.spawned();
    assert_eq!(sp.len(), 1);
    assert_eq!(sp[0].program, "/opt/yo/bin/yo");
    assert_eq!(sp[0].args, ["_end-session", "--runner=iterm", "s1", "30"]);
}

#[test]
fn a_session_not_running_is_left_alone_and_a_dry_run_ends_nothing() {
    let t = T::new();
    running(&t);
    // Not running: nothing to end.
    fs::remove_file(t.home.join(".claude/sessions/30.json")).unwrap();
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
    // Running, under a dry runner: said, not done.
    running(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");
    let (_, plan) = plan_down(
        &t.ctx(),
        &Runners::only(Closer::default()),
        &t.wt(),
        DownOpts::default(),
    )
    .unwrap();
    let end: Vec<Action> = plan
        .actions
        .into_iter()
        .filter(|a| matches!(a, Action::EndSession { .. }))
        .collect();
    let mut said = Said(Vec::new());
    execute(
        &t.ctx(),
        &Plan {
            notes: vec![],
            actions: end,
        },
        &Runners::dry(),
        &mut said,
    )
    .unwrap();
    assert!(t.sys.signals().is_empty() && t.sys.spawned().is_empty());
    assert_eq!(said.0, ["dry end: the claude session s1 (pid 30)"]);
}

#[test]
fn from_inside_it_with_no_tab_to_close_it_is_left_running() {
    // Another terminal: nothing closes, so nothing ends it either; the
    // /yo-down skill tells the user it's still open.
    let t = T::new();
    running(&t);
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "s1");
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert_eq!(
        plan.actions[3..],
        [Action::CloseOwnTab {
            pane: None,
            tab: Some("pty-W/40".into()),
        }]
    );
}

#[test]
fn from_a_shell_in_another_tab_it_is_left_running() {
    // `yo down` typed in some other tab's shell under the directory: that
    // session isn't this tab's to end.
    let t = T::new();
    running(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:OTHER");
    let (_, plan) = plan_down(
        &t.ctx(),
        &Runners::only(&Elsewhere),
        &t.wt(),
        DownOpts::default(),
    )
    .unwrap();
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
    assert_eq!(
        plan.notes,
        [Note::Info(
            "its claude session (pid 30) isn't in this tab, so it's left running".into()
        )]
    );
    // A runner that can't say which tab it's in ends nothing either.
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
    assert_eq!(
        plan.notes,
        [Note::Info(
            "its claude session (pid 30) is left running: yo can't tell it's in this tab".into()
        )]
    );
}

#[test]
fn from_the_cli_its_in_place_session_is_found_by_its_tab() {
    // Two sessions in place in one checkout (two PR reviews), each in its
    // own tab. The CLI pane has neither YO_SESSION_KEY nor a session id: the
    // tab picks the record, and only its session ends (#52).
    let t = T::new();
    let dir = t.home.join("src/api");
    let sessions = t.home.join(".claude/sessions");
    fs::create_dir_all(&sessions).unwrap();
    for (id, tab, shell, pid, tty) in [
        ("a", "pty-W/9", 21, 31, "ttys010"),
        ("b", "pty-W/40", 22, 32, "ttys011"),
    ] {
        t.record(
            &format!("id-{id}"),
            Record {
                worktree: dir.clone(),
                session_id: Some(id.into()),
                mode: Some(Mode::Here),
                tab: Some(tab.into()),
                name: Some(format!("sesh_{id}")),
                ..Record::default()
            },
        );
        fs::write(
            sessions.join(format!("{pid}.json")),
            format!(
                r#"{{"pid":{pid},"sessionId":"{id}","cwd":"{}","kind":"interactive"}}"#,
                dir.display()
            ),
        )
        .unwrap();
        t.sys.add_process(shell, "-zsh", Some(tty));
        t.sys.add_child(pid, "claude", Some(tty), shell);
    }
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");

    // In tab pty-W/40: b's.
    let (found, plan) = plan_down(
        &t.ctx(),
        &Runners::only(Closer::default()),
        &dir,
        DownOpts::default(),
    )
    .unwrap();
    assert!(matches!(found, Found::InPlace { key: Some(Key(k)), .. } if k == "id-b"));
    assert_eq!(
        plan.actions,
        [
            Action::DropRecord(Key("id-b".into())),
            Action::EndSession {
                harness: "claude".into(),
                id: "b".into(),
                pid: 32,
                after_close: None,
            },
            Action::CloseOwnTab {
                pane: Some(OwnPane {
                    runner: RunnerKind::Iterm,
                    id: "w0t1p0:CLI".into(),
                }),
                tab: None,
            },
        ]
    );
    // In tab pty-W/9: a's.
    let (found, plan) = plan_down(
        &t.ctx(),
        &Runners::only(&Elsewhere),
        &dir,
        DownOpts::default(),
    )
    .unwrap();
    assert!(matches!(found, Found::InPlace { key: Some(Key(k)), .. } if k == "id-a"));
    assert!(plan.actions.contains(&Action::EndSession {
        harness: "claude".into(),
        id: "a".into(),
        pid: 31,
        after_close: None,
    }));
    // A tab that's neither's: refused, by name.
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:OTHER");
    let m = refused(plan_down(
        &t.ctx(),
        &Runners::only(Closer::default()),
        &dir,
        DownOpts::default(),
    ));
    assert!(m.contains("\n        sesh_a\n        sesh_b\n"), "{m}");
}

impl crate::runner::Runner for Elsewhere {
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
        true
    }
    fn close_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> bool {
        unreachable!()
    }
    fn own_tab(&self, _: &dyn crate::sys::Sys, _: &str) -> Option<String> {
        Some("pty-W/9".into())
    }
}

mod named;

#[test]
fn from_inside_a_shared_daemon_nothing_of_the_environments_is_touched() {
    let t = T::new();
    let dir = t.home.join("plain");
    fs::create_dir_all(&dir).unwrap();
    let rec = |id: &str| Record {
        worktree: dir.clone(),
        session_id: Some(id.into()),
        harness: Some("codex".into()),
        mode: Some(Mode::Here),
        tab: Some("pty-A/1".into()),
        ..Record::default()
    };
    t.record("id-c1", rec("c1"));
    t.record("id-other", rec("other"));
    let fake = crate::fake::FakeCodex { sys: &t.sys };
    fake.running(&[("c1", 40, &dir)]);
    fake.daemon(40);
    // The daemon's environment: whoever started it.
    t.sys.set_env("ITERM_SESSION_ID", "w0t0p0:STARTER");
    t.sys.set_env("YO_SESSION_KEY", "id-other");
    t.sys.set_env("CODEX_THREAD_ID", "c1");
    // A daemon started from inside a Claude session hands that on too.
    t.record(
        "id-starter",
        Record {
            harness: None,
            ..rec("starter")
        },
    );
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "starter");
    assert_eq!(t.ctx().own_session().as_deref(), Some("c1"));
    assert_eq!(t.ctx().own_pane(), None);

    let (found, plan) = plan_down(&t.ctx(), &Runners::dry(), &dir, DownOpts::default()).unwrap();
    assert!(
        matches!(&found, Found::InPlace { key: Some(k), .. } if k.0 == "id-c1"),
        "{found:?}"
    );
    assert_eq!(plan.actions, [Action::DropRecord(Key("id-c1".into()))]);
    assert!(
        matches!(&plan.notes[..], [Note::Warn(_), Note::Info(i)] if i.contains("left open")),
        "{:?}",
        plan.notes
    );
}

/// A Claude background session (job `8c7538c7`) running in the worktree,
/// on its supervisor's terminal, last taken over in tab `@3` of the second
/// runner, which still shows `claude attach` there.
fn running_bg(t: &T) -> crate::runner::Recorder {
    t.in_worktree("");
    t.record(
        "src__api-worktrees__feat",
        Record {
            worktree: t.wt(),
            name: Some("feat".into()),
            session_id: Some("8c7538c7-1".into()),
            background: Some("8c7538c7".into()),
            runner: Some(RunnerKind::Second),
            tab: Some("@3".into()),
            ..Record::default()
        },
    );
    let dir = t.home.join(".claude/sessions");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("30.json"),
        format!(
            r#"{{"pid":30,"sessionId":"8c7538c7-1","cwd":"{}","kind":"bg","jobId":"8c7538c7","status":"idle"}}"#,
            t.wt().display()
        ),
    )
    .unwrap();
    t.sys.add_process(30, "claude", Some("ttys050"));
    t.sys.add_process(41, "claude", Some("ttys003"));
    t.sys.set_command(41, "claude attach 8c7538c7");
    t.sys.set_foreground("ttys003", 41);
    crate::runner::Recorder(
        std::sync::Mutex::default(),
        Some(crate::runner::Tabs {
            ttys: vec!["/dev/ttys003".into()],
            tabs: vec!["@3".into()],
            panes: vec![crate::runner::Pane {
                tty: "/dev/ttys003".into(),
                tab: "@3".into(),
                title: String::new(),
            }],
        }),
    )
}

fn stop(plan: &Plan) -> Option<(String, bool)> {
    plan.actions.iter().find_map(|a| match a {
        Action::StopBackground { call, detached, .. } => Some((call.line(), *detached)),
        _ => None,
    })
}

#[test]
fn from_inside_a_background_session_it_is_stopped_last_detached() {
    let t = T::new();
    let second = running_bg(&t);
    // Its environment is its supervisor's: a pane and key there are
    // another's, and ignored.
    t.sys.set_env("CLAUDE_JOB_DIR", "/h/.claude/jobs/8c7538c7");
    t.sys.set_env("CLAUDE_CODE_SESSION_ID", "8c7538c7-1");
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:SOMEONE");
    t.sys.set_env("YO_SESSION_KEY", "someone-else");
    let runners = Runners::pair(crate::runner::Untouched, &second);
    let (_, plan) = plan_down(&t.ctx(), &runners, &t.wt(), DownOpts::default()).unwrap();
    assert_eq!(
        plan.actions[3],
        Action::CloseTab {
            runner: RunnerKind::Second,
            tab: "@3".into(),
        }
    );
    let (line, detached) = stop(&plan).unwrap();
    assert!(line.ends_with(" claude stop 8c7538c7"), "{line}");
    assert!(detached);
    assert!(matches!(
        plan.actions.last(),
        Some(Action::StopBackground { .. })
    ));
    // Never a signal: its supervisor would start it again.
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. } | Action::CloseOwnTab { .. }))
    );
    let run = Plan {
        notes: vec![],
        actions: plan.actions[3..].to_vec(),
    };
    execute(&t.ctx(), &run, &runners, &mut Said(Vec::new())).unwrap();
    assert_eq!(second.calls(), ["close @3"]);
    assert!(t.sys.signals().is_empty());
    let sp = t.sys.spawned();
    assert_eq!(sp.len(), 1);
    assert_eq!(sp[0].program, "sh");
    assert_eq!(sp[0].args, ["-c".to_string(), format!("sleep 1; {line}")]);
}

#[test]
fn from_a_shell_a_background_session_is_stopped_then_the_tab_closed() {
    let t = T::new();
    let _ = running_bg(&t);
    t.sys.set_env("ITERM_SESSION_ID", "w0t1p0:CLI");
    let (_, plan) = plan_down(&t.ctx(), &Runners::dry(), &t.wt(), DownOpts::default()).unwrap();
    let (line, detached) = stop(&plan).unwrap();
    assert!(line.ends_with(" claude stop 8c7538c7"), "{line}");
    assert!(!detached);
    assert_eq!(
        plan.actions[4..],
        [Action::CloseOwnTab {
            pane: Some(OwnPane {
                runner: RunnerKind::Iterm,
                id: "w0t1p0:CLI".into(),
            }),
            tab: None,
        }]
    );
    assert!(
        !plan
            .actions
            .iter()
            .any(|a| matches!(a, Action::EndSession { .. }))
    );
}

#[test]
fn a_codex_background_session_stopped_from_inside_is_left_to_end_its_turn() {
    // yo runs as one of its turn's commands: the plan says (and does) what
    // happens, not an interrupt that would cut yo short.
    let t = TempDir::new().unwrap();
    let sys = Arc::new(FakeSys::new(t.path()));
    let ctx = Ctx::load(sys, t.path()).unwrap();
    let l = LiveSession {
        harness: "codex".into(),
        id: "01a23451-f5c0-70c3-9fa8-f40b2e9221b4".into(),
        pid: 70,
        cwd: t.path().to_path_buf(),
        name: None,
        updated_at: 0,
        status: None,
        status_since: None,
        shared: None,
        background: Some("01a23451-f5c0-70c3-9fa8-f40b2e9221b4".into()),
        context_pct: None,
        focus: crate::harness::LiveFocus::default(),
    };
    for (inside, how) in [
        (true, "once its turn ends"),
        (false, "its turn interrupted"),
    ] {
        let Some(Action::StopBackground { call, detached, .. }) =
            stop_background(&ctx, None, &l, "feat", inside)
        else {
            panic!()
        };
        assert_eq!(detached, inside);
        assert!(
            matches!(&call, BgCall::Server(ServerCall::Stop { ending, .. }) if *ending == inside)
        );
        assert_eq!(call.how(), how);
    }
}
