use std::fs;
use std::io::{self, BufReader};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use yo_client::{Client, serve};
use yo_core::fake::{FakeSys, TempDir};
use yo_core::ledger::Ledger;
use yo_core::runner::Runners;

use super::*;

/// Each test, `both!(name)` after it, runs twice: on [`Local`] itself, and
/// through [`Client`] to a [`serve`] of it over a pipe, as the app reaches
/// it in a `yo _api`. So every call means the same both ways.
macro_rules! both {
    ($name:ident) => {
        mod $name {
            #[test]
            fn in_process() {
                super::$name(super::Way::Local);
            }

            #[test]
            fn over_a_pipe() {
                super::$name(super::Way::Client);
            }
        }
    };
}

/// How a test reaches the API.
#[derive(Clone, Copy)]
enum Way {
    Local,
    Client,
}

/// The API a test calls, one [`Way`] or the other, and its ledger, to look
/// at what a call did.
struct Under {
    api: Box<dyn Api>,
    ledger: Ledger,
}

impl Under {
    fn new(way: Way, mut local: Local) -> Under {
        let ledger = local.ctx.ledger();
        let api: Box<dyn Api> = match way {
            Way::Local => Box::new(local),
            Way::Client => {
                let (calls_r, calls_w) = io::pipe().unwrap();
                let (replies_r, replies_w) = io::pipe().unwrap();
                // Ends when the client does, and its pipe with it.
                std::thread::spawn(move || {
                    serve(&mut local, BufReader::new(calls_r), replies_w).unwrap()
                });
                Box::new(Client::over(BufReader::new(replies_r), calls_w))
            }
        };
        Under { api, ledger }
    }
}

impl Deref for Under {
    type Target = dyn Api;
    fn deref(&self) -> &(dyn Api + 'static) {
        &*self.api
    }
}

impl DerefMut for Under {
    fn deref_mut(&mut self) -> &mut (dyn Api + 'static) {
        &mut *self.api
    }
}

/// A ledger of `(name, repo, harness)` sessions, `a` of them running as
/// Claude (pid 41, in ttys003) and waiting on a permission prompt. Repo
/// `api` is on GitHub, where `a`'s branch has a merged PR.
fn local(way: Way, sessions: &[(&str, &str, &str)]) -> (TempDir, Under) {
    let (t, l, _) = local_with(way, sessions);
    (t, l)
}

/// [`local`], and its fake `Sys`, to answer more commands.
fn local_with(way: Way, sessions: &[(&str, &str, &str)]) -> (TempDir, Under, Arc<FakeSys>) {
    let t = TempDir::new().unwrap();
    let home = t.path();
    fs::create_dir_all(home.join(".config/yo")).unwrap();
    let config =
        serde_json::json!({"repos": {"api": {"path": home.join("api"), "github": "o/api"}}});
    fs::write(home.join(".config/yo/config.json"), config.to_string()).unwrap();
    let sys = Arc::new(FakeSys::new(home));
    sys.answer_ok(
        "gh",
        &[
            "pr",
            "list",
            "--repo",
            "o/api",
            "--state",
            "all",
            "--limit",
            "800",
            "--json",
            "number,headRefName,state",
        ],
        r#"[{"number": 9, "headRefName": "issue_a", "state": "MERGED"}]"#,
    );
    let ledger = home.join(".local/state/yo/sessions");
    fs::create_dir_all(&ledger).unwrap();
    for (name, repo, harness) in sessions {
        let dir = home.join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut rec = serde_json::json!({
            "worktree": dir, "sessionId": format!("s-{name}"), "name": name,
            "repo": repo, "harness": harness, "brief": format!("do {name}"),
        });
        // b runs in tmux; the rest name no runner, so they're iTerm's.
        if *name == "b" {
            rec["runner"] = "tmux".into();
        }
        fs::write(ledger.join(format!("{name}.json")), rec.to_string()).unwrap();
        let dir = dir.to_string_lossy().into_owned();
        let branch = format!("issue_{name}");
        sys.answer_ok("git", &["-C", &dir, "branch", "--show-current"], &branch);
    }
    let claude = home.join(".claude/sessions");
    fs::create_dir_all(&claude).unwrap();
    let live = serde_json::json!({
        "pid": 41, "sessionId": "s-a", "cwd": home.join("a"),
        "status": "waiting", "waitingFor": "permission prompt",
    });
    fs::write(claude.join("41.json"), live.to_string()).unwrap();
    sys.add_process(41, "claude", Some("ttys003"));
    let ctx = Ctx::load(sys.clone(), home).unwrap();
    let cwd = home.to_path_buf();
    (
        t,
        Under::new(way, Local::new(ctx, Runners::dry(), cwd)),
        sys,
    )
}

fn sessions_are_yo_sessions_rows_filtered_with_what_there_is_to_filter_by(way: Way) {
    let (_t, mut local) = local(
        way,
        &[
            ("b", "web", "codex"),
            ("a", "api", "claude"),
            ("c", "api", "claude"),
        ],
    );
    let all = local.sessions(&Filter::default()).unwrap();
    let rows: Vec<(&str, State, &str)> = all
        .rows
        .iter()
        .map(|s| (s.name.as_deref().unwrap(), s.state, s.state_words.as_str()))
        .collect();
    // Needing you first, then the rest in the ledger's order.
    assert_eq!(
        rows,
        [
            ("a", State::NeedsYou, "needs you: permission"),
            ("b", State::Ready, "ready"),
            ("c", State::Ready, "ready"),
        ]
    );
    assert_eq!(all.rows[0].brief.as_deref(), Some("do a"));
    assert_eq!(
        (all.rows[0].runner.as_str(), all.rows[1].runner.as_str()),
        ("iterm", "tmux")
    );
    // gh's state, as the API says it.
    let pr = Pr {
        number: 9,
        state: "merged".into(),
    };
    assert_eq!(all.rows[0].pr, Some(pr));
    assert_eq!(all.rows[1].pr, None);
    assert_eq!(
        (all.repos, all.harnesses),
        (
            vec!["api".to_string(), "web".to_string()],
            vec!["claude".to_string(), "codex".to_string()]
        )
    );
    let api = local
        .sessions(&Filter {
            repo: Some("api".into()),
            ..Filter::default()
        })
        .unwrap();
    let names: Vec<_> = api.rows.iter().filter_map(|s| s.name.as_deref()).collect();
    // The choices are still every record's.
    assert_eq!(
        (names, api.records, api.repos.len()),
        (vec!["a", "c"], 3, 2)
    );
    let needs_me = local
        .sessions(&Filter {
            needs_me: true,
            ..Filter::default()
        })
        .unwrap();
    assert_eq!(needs_me.rows.len(), 1);
    // How many need you is every record's, whatever the filter: `a`
    // needs you, though the filter keeps only `b`.
    let codex = local
        .sessions(&Filter {
            harness: Some("codex".into()),
            ..Filter::default()
        })
        .unwrap();
    assert_eq!(codex.rows.len(), 1);
    assert_eq!(
        (all.needs_you, codex.needs_you, needs_me.needs_you),
        (1, 1, 1)
    );
}
both!(sessions_are_yo_sessions_rows_filtered_with_what_there_is_to_filter_by);

fn focus_brings_a_running_session_forward_and_refuses_a_stopped_one(way: Way) {
    let (_t, mut local) = local(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    let done = local.focus("a").unwrap();
    assert_eq!(done.notes, ["dry focus: /dev/ttys003"]);
    let err = local.focus("b").unwrap_err();
    assert_eq!(err.0, "b isn't running (yo resume b reopens it)");
    let err = local.focus("nope").unwrap_err();
    assert_eq!(err.0, "no session 'nope' in the ledger");
}
both!(focus_brings_a_running_session_forward_and_refuses_a_stopped_one);

fn send_types_into_a_running_session_in_the_background_and_resumes_a_stopped_one_with_it(way: Way) {
    let (t, mut local) = local(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    // At its permission prompt, unseen Enter could answer it: refused.
    assert_eq!(
        local.send("a", "go on").unwrap_err().0,
        "a is waiting on you (permission prompt), so yo didn't type your message: \
         unseen, its Enter could answer that. Bring its tab forward (yo NAME without --no-focus, or yo tui's Enter) and answer it first"
    );
    idle(&t);
    let done = local.send("a", "go on").unwrap();
    assert_eq!(
        done.notes,
        ["dry type: /dev/ttys003, without bringing it forward: go on"]
    );
    // The same for Codex, by its own state: typed, not `codex queue`d.
    let (_c, mut codex) = codex_working(way);
    assert_eq!(
        codex.send("a", "go on").unwrap().notes,
        ["dry type: /dev/ttys020, without bringing it forward: go on"]
    );
    let done = local.send("b", "go on").unwrap();
    let b = t.path().join("b");
    assert_eq!(done.notes, [format!("resuming b (s-b) in {}", b.display())]);
    assert_eq!(local.send("b", "  ").unwrap_err().0, "nothing to send");
    assert_eq!(
        local.send("nope", "hi").unwrap_err().0,
        "no session 'nope' in the ledger"
    );
}
both!(send_types_into_a_running_session_in_the_background_and_resumes_a_stopped_one_with_it);

/// Session `a` as Codex, working (its rollout says a turn started), with
/// yo's hooks installed and approved, so a prompt would be logged: none
/// is, so it isn't waiting on you.
fn codex_working(way: Way) -> (TempDir, Under) {
    let (t, _, sys) = local_with(way, &[("a", "api", "codex")]);
    fs::remove_file(t.path().join(".claude/sessions/41.json")).unwrap();
    let cwd = t.path().join("a");
    let fake = yo_core::fake::FakeCodex { sys: &sys };
    fake.rollout(
        "2026/11/27",
        "s-a",
        &cwd,
        "2026-11-27T03:53:30.908Z",
        "cli",
        "Plucky Gary",
    );
    fake.running(&[("s-a", 40, &cwd)]);
    let ctx = Ctx::load(sys.clone(), t.path()).unwrap();
    let hook = ctx.harness("codex").unwrap().global_hook(&*sys).unwrap();
    fs::write(&hook.path, hook.with.unwrap()).unwrap();
    let approvals: String = ["session_end", "permission_request"]
        .iter()
        .map(|key| {
            format!(
                "[hooks.state.\"{}:{key}:0:0\"]\ntrusted_hash = \"x\"\n",
                hook.path.display()
            )
        })
        .collect();
    fs::write(t.path().join(".codex/config.toml"), approvals).unwrap();
    let local = Local::new(ctx, Runners::dry(), t.path().to_path_buf());
    (t, Under::new(way, local))
}

/// Session `a`, done with its turn rather than at its prompt.
fn idle(t: &TempDir) {
    let f = t.path().join(".claude/sessions/41.json");
    let live = serde_json::json!({
        "pid": 41, "sessionId": "s-a", "cwd": t.path().join("a"), "status": "idle",
    });
    fs::write(f, live.to_string()).unwrap();
}

fn resume_refuses_what_yo_resume_refuses(way: Way) {
    let (t, mut local) = local(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    assert_eq!(
        local.resume("a").unwrap_err().0,
        "a is already running (pid 41)"
    );
    let done = local.resume("b").unwrap();
    let b = t.path().join("b");
    assert_eq!(done.notes, [format!("resuming b (s-b) in {}", b.display())]);
    fs::remove_dir(&b).unwrap();
    assert_eq!(
        local.resume("b").unwrap_err().0,
        format!("b's directory is gone: {}", b.display())
    );
}
both!(resume_refuses_what_yo_resume_refuses);

fn down(key: &str, children: bool) -> Down {
    Down {
        key: key.into(),
        children,
        only: None,
    }
}

/// A session `name` from `from`, in a yo worktree of `api` (not running),
/// with `status` its `git status --porcelain`.
fn in_worktree(t: &TempDir, sys: &FakeSys, name: &str, from: &str, status: &str) -> PathBuf {
    let home = t.path();
    let clone = home.join("api");
    fs::create_dir_all(clone.join(".git")).unwrap();
    let wt = home.join("api-worktrees").join(name);
    fs::create_dir_all(&wt).unwrap();
    let rec = serde_json::json!({
        "worktree": wt, "sessionId": format!("s-{name}"), "name": name,
        "repo": "api", "harness": "claude", "from": from,
    });
    let ledger = home.join(".local/state/yo/sessions");
    fs::write(ledger.join(format!("{name}.json")), rec.to_string()).unwrap();
    let w = wt.display().to_string();
    let git = |args: &[&str], out: &str| {
        let mut a = vec!["-C", w.as_str()];
        a.extend_from_slice(args);
        sys.answer_ok("git", &a, out);
    };
    git(&["rev-parse", "--show-toplevel"], &w);
    git(
        &["rev-parse", "--git-common-dir"],
        &clone.join(".git").display().to_string(),
    );
    git(&["rev-parse", "--abbrev-ref", "HEAD"], name);
    git(&["status", "--porcelain"], status);
    git(&["log", "--oneline", "origin/main..HEAD"], "");
    wt
}

/// Whether anything was asked to remove a worktree.
fn removed_any(sys: &FakeSys) -> bool {
    sys.calls()
        .iter()
        .any(|c| c.program == "git" && c.args.iter().any(|a| a == "remove"))
}

/// The ledger's names, sorted.
fn names(t: &TempDir) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(t.path().join(".local/state/yo/sessions"))
        .unwrap()
        .map(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .replace(".json", "")
        })
        .collect();
    v.sort();
    v
}

fn down_previews_as_its_dry_run_says_and_refuses_what_yes_refuses(way: Way) {
    let (t, mut local) = local(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    let b = t.path().join("b");
    let p = local.down_preview(&down("b", false)).unwrap();
    assert_eq!(
        p,
        Preview {
            lines: vec![
                "Tearing down b would:".into(),
                format!(
                    "  leave {} exactly as it is (not a yo worktree to remove)",
                    b.display()
                ),
                "  forget it in yo's session ledger (b)".into(),
                "  (no tab recorded for it: none to close)".into(),
            ],
            go: true,
            keys: vec!["b".into()],
        }
    );
    // Previewing changed nothing.
    assert_eq!(names(&t), ["a", "b"]);
    // a is waiting on a permission prompt: mid-turn, so still working.
    let refused = "refusing: a is still working";
    assert_eq!(
        local.down_preview(&down("a", false)).unwrap_err().0,
        refused
    );
    assert_eq!(local.down(&down("a", false)).unwrap_err().0, refused);
    assert_eq!(names(&t), ["a", "b"]);
    let done = local.down(&down("b", false)).unwrap();
    assert_eq!(done.notes, ["b torn down."]);
    assert_eq!(names(&t), ["a"]);
}
both!(down_previews_as_its_dry_run_says_and_refuses_what_yes_refuses);

fn down_of_a_sessions_children_skips_the_working_ones(way: Way) {
    let (t, mut local) = local(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    // c and a both came from b; a is still working.
    let ledger = t.path().join(".local/state/yo/sessions");
    let c = serde_json::json!({
        "worktree": t.path().join("b"), "sessionId": "s-c", "name": "c",
        "repo": "api", "harness": "claude", "from": "b",
    });
    fs::write(ledger.join("c.json"), c.to_string()).unwrap();
    let mut a: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(ledger.join("a.json")).unwrap()).unwrap();
    a["from"] = "b".into();
    fs::write(ledger.join("a.json"), a.to_string()).unwrap();
    let p = local.down_preview(&down("b", true)).unwrap();
    assert!(p.go);
    assert_eq!(p.lines[0], "Tearing down c would:");
    assert_eq!(
        p.lines[p.lines.len() - 2..],
        ["Skipped:", "  a: may still be working"]
    );
    let done = local.down(&down("b", true)).unwrap();
    assert_eq!(done.notes, ["torn down: c.", "skipped: a."]);
    assert_eq!(names(&t), ["a", "b"]);
    // None left to tear down.
    let p = local.down_preview(&down("c", true));
    assert_eq!(p.unwrap_err().0, "no session 'c' in the ledger");
    let p = local.down_preview(&down("a", true)).unwrap();
    assert_eq!(
        p,
        Preview {
            lines: vec!["no sessions in the ledger were started from a.".into()],
            go: false,
            keys: vec![],
        }
    );
}
both!(down_of_a_sessions_children_skips_the_working_ones);

fn sweep_lists_every_verdict_and_removes_only_whats_chosen(way: Way) {
    let (t, mut local, sys) = local_with(way, &[]);
    let clone = t.path().join("api");
    let gone = t.path().join("api-worktrees/old");
    let clone_s = clone.to_string_lossy().into_owned();
    // Without a clone, said so.
    let s = local.sweep_preview().unwrap();
    assert_eq!(s.rows, []);
    assert_eq!(
        s.notes,
        [format!("api: no clone at {} — skipped", clone.display())]
    );
    fs::create_dir_all(&clone).unwrap();
    let list = format!(
        "worktree {clone_s}\nbranch refs/heads/main\n\nworktree {}\nbranch refs/heads/old\n",
        gone.display()
    );
    sys.answer_ok(
        "git",
        &["-C", &clone_s, "worktree", "list", "--porcelain"],
        &list,
    );
    let s = local.sweep_preview().unwrap();
    // Listing removed nothing.
    assert!(!removed_any(&sys));
    assert_eq!(
        s.rows,
        [Worktree {
            repo: "api".into(),
            path: gone.display().to_string(),
            branch: Some("old".into()),
            verdict: Verdict::Dead,
            why: "directory is gone (prunable)".into(),
        }]
    );
    assert_eq!(local.sweep(&[]).unwrap_err().0, "no worktrees chosen");
    let done = local.sweep(&[gone.display().to_string()]).unwrap();
    assert!(removed_any(&sys), "{done:?}");
    // One chosen that sweep doesn't list is kept.
    let done = local.sweep(&["/elsewhere".into()]).unwrap();
    assert_eq!(done.notes, ["1 of 1 chosen kept: no longer removable"]);
}
both!(sweep_lists_every_verdict_and_removes_only_whats_chosen);

fn uncommitted_work_is_never_lost_from_here(way: Way) {
    let (t, mut local, sys) = local_with(way, &[("b", "api", "claude")]);
    let wt = in_worktree(&t, &sys, "w", "b", "?? notes.txt");
    let lost = "refusing: these uncommitted changes would be lost:";
    let e = local.down_preview(&down("w", false)).unwrap_err().0;
    assert!(e.starts_with(lost) && e.contains("?? notes.txt"), "{e}");
    let e = local.down(&down("w", false)).unwrap_err().0;
    assert!(e.starts_with(lost), "{e}");
    // As a child, it's skipped.
    let p = local.down_preview(&down("b", true)).unwrap();
    assert!(!p.go);
    assert_eq!(
        p.lines,
        [
            "Skipped:",
            "  w: uncommitted changes (--discard to lose them):",
            "        ?? notes.txt",
            "nothing to tear down.",
        ]
    );
    assert_eq!(
        local.down(&down("b", true)).unwrap_err().0,
        "nothing to tear down among b's sessions"
    );
    assert!(!removed_any(&sys));
    assert!(wt.is_dir());
    assert_eq!(names(&t), ["b", "w"]);
}
both!(uncommitted_work_is_never_lost_from_here);

fn down_of_children_tears_down_only_those_previewed_and_says_which_failed(way: Way) {
    let (t, mut local, sys) = local_with(way, &[("b", "api", "claude"), ("c", "api", "claude")]);
    let ledger = t.path().join(".local/state/yo/sessions");
    let from_b = |name: &str| {
        let path = ledger.join(format!("{name}.json"));
        let mut rec: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        rec["from"] = "b".into();
        fs::write(&path, rec.to_string()).unwrap();
    };
    from_b("c");
    // Clean, but git won't remove it (the fake has no answer for that).
    in_worktree(&t, &sys, "w", "b", "");
    let p = local.down_preview(&down("b", true)).unwrap();
    assert_eq!(p.keys, ["c", "w"]);
    // Started from b after the preview.
    fs::write(
        ledger.join("z.json"),
        serde_json::json!({
            "worktree": t.path().join("c"), "sessionId": "s-z", "name": "z",
            "repo": "api", "harness": "claude", "from": "b",
        })
        .to_string(),
    )
    .unwrap();
    let done = local
        .down(&Down {
            only: Some(p.keys),
            ..down("b", true)
        })
        .unwrap();
    assert_eq!(done.notes[0], "torn down: c.");
    assert!(done.notes[1].starts_with("not torn down: w ("), "{done:?}");
    assert_eq!(done.notes[2], "skipped: z.");
    assert_eq!(names(&t), ["b", "w", "z"]);
}
both!(down_of_children_tears_down_only_those_previewed_and_says_which_failed);

/// A machine with repo `api` (worked on in place, so nothing's fetched)
/// and repo `web` in profile `work`, with nothing in the ledger.
fn starter(way: Way) -> (TempDir, Under) {
    let t = TempDir::new().unwrap();
    let home = t.path();
    fs::create_dir_all(home.join(".config/yo")).unwrap();
    fs::create_dir_all(home.join("api")).unwrap();
    let config = serde_json::json!({
        "defaults": {"harness": "codex", "defaultRepo": "api"},
        "repos": {"api": {"path": home.join("api"), "mode": "here"}},
        "profiles": {"work": {"repos": {"web": {"path": home.join("web")}}}},
    });
    fs::write(home.join(".config/yo/config.json"), config.to_string()).unwrap();
    let sys = Arc::new(FakeSys::new(home));
    // A session id each.
    sys.push_ids((1..=9).map(|i| format!("00000000-0000-4000-8000-00000000000{i}")));
    let ctx = Ctx::load(sys, home).unwrap();
    let cwd = home.to_path_buf();
    (t, Under::new(way, Local::new(ctx, Runners::dry(), cwd)))
}

fn start_options_are_the_configs_with_the_default_harness_first(way: Way) {
    let (_t, mut local) = starter(way);
    let o = local.start_options().unwrap();
    assert_eq!(o.repos, ["api", "web"]);
    assert_eq!(o.profiles, ["work"]);
    assert_eq!(o.harnesses, ["codex", "claude", "agy"]);
    assert_eq!(o.default_repo.as_deref(), Some("api"));
}
both!(start_options_are_the_configs_with_the_default_harness_first);

fn start_creates_the_session_as_yo_does_with_its_brief_whole(way: Way) {
    let (_t, mut local) = starter(way);
    let brief = "first line\n\nsecond line, \"quoted\"\n";
    let done = local
        .start(&Start {
            repo: Some("api".into()),
            harness: Some("claude".into()),
            title: Some("A title".into()),
            input: Some(" tuistart ".into()),
            brief: brief.into(),
            ..Start::default()
        })
        .unwrap();
    assert_eq!(done.notes.last().unwrap(), "started tuistart.", "{done:?}");
    let all = local.ledger.all();
    let [e] = &all[..] else { panic!("{all:?}") };
    let r = &e.record;
    assert_eq!(r.name.as_deref(), Some("tuistart"));
    assert_eq!(r.brief.as_deref(), Some(brief));
    assert_eq!(r.harness.as_deref(), Some("claude"));
    assert_eq!(r.repo.as_deref(), Some("api"));
    assert_eq!(r.title.as_deref(), Some("A title"));
    // It's in the next look.
    let l = local.sessions(&Filter::default()).unwrap();
    assert_eq!(l.rows[0].name.as_deref(), Some("tuistart"));
}
both!(start_creates_the_session_as_yo_does_with_its_brief_whole);

fn start_from_a_session_reports_back_to_it_and_lists_under_it(way: Way) {
    let (_t, mut local) = starter(way);
    local
        .start(&Start {
            repo: Some("api".into()),
            harness: Some("claude".into()),
            input: Some("child".into()),
            brief: "go".into(),
            from: Some("boss".into()),
            ..Start::default()
        })
        .unwrap();
    let all = local.ledger.all();
    let [e] = &all[..] else { panic!("{all:?}") };
    assert_eq!(e.record.from.as_deref(), Some("boss"));
    let brief = e.record.brief.as_deref().unwrap();
    assert!(
        brief.starts_with("go ") && brief.contains("boss"),
        "{brief}"
    );
    let key = e.key.0.clone();
    let mut under = |from: &str| {
        let f = Filter {
            from: Some(from.into()),
            ..Filter::default()
        };
        let l = local.sessions(&f).unwrap();
        l.rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>()
    };
    assert_eq!(under("boss"), [key]);
    assert!(under("other").is_empty());
}
both!(start_from_a_session_reports_back_to_it_and_lists_under_it);

fn start_refuses_what_yo_refuses_and_what_it_cant_ask(way: Way) {
    let (_t, mut local) = starter(way);
    let start = |input: &str, brief: &str| Start {
        input: Some(input.into()),
        brief: brief.into(),
        ..Start::default()
    };
    assert_eq!(
        local.start(&start("x", " \n")).unwrap_err().0,
        "no brief: nothing started"
    );
    // yo-core's own refusal.
    let e = local
        .start(&Start {
            repo: Some("nope".into()),
            ..start("x", "go")
        })
        .unwrap_err()
        .0;
    assert!(e.starts_with("--repo must be one of: api | web"), "{e}");
    // A repo's or profile's name isn't taken as the session's.
    for n in ["web", "work"] {
        assert_eq!(
            local.start(&start(n, "go")).unwrap_err().0,
            format!("'{n}' is a repo's or profile's name: name the session something else")
        );
    }
    // An unregistered repo's issue: not placed from here.
    let e = local
        .start(&start("https://github.com/o/other/issues/3", "go"))
        .unwrap_err()
        .0;
    assert_eq!(
        e,
        "o/other isn't registered: start it once from a shell (yo https://github.com/o/other/issues/3), where yo asks where it goes"
    );
    assert!(local.ledger.all().is_empty());
}
both!(start_refuses_what_yo_refuses_and_what_it_cant_ask);

fn start_with_no_name_is_unnamed_and_a_taken_name_still_creates(way: Way) {
    let (_t, mut local) = starter(way);
    // The first with its repo given: only a name-less `yo` falls back to
    // the default repo, so with a repo given the brief taken as a name
    // would still start; the checks on the records below catch it.
    for (input, repo) in [
        (None, Some("api".into())),
        (None, None),
        (Some("  ".into()), None),
    ] {
        let done = local
            .start(&Start {
                repo,
                input,
                brief: "go".into(),
                ..Start::default()
            })
            .unwrap();
        assert!(
            done.notes.last().unwrap().starts_with("started "),
            "{done:?}"
        );
    }
    // A name already in the ledger: a new session, as `yo` with a flag
    // starts one, not a reach of the old.
    let named = Start {
        repo: Some("api".into()),
        input: Some("again".into()),
        brief: "go".into(),
        ..Start::default()
    };
    local.start(&named).unwrap();
    local.start(&named).unwrap();
    let all = local.ledger.all();
    let again = all
        .iter()
        .filter(|e| e.record.name.as_deref() == Some("again"))
        .count();
    // Unnamed ones went to the default repo, with names of their own.
    assert_eq!((all.len(), again), (5, 2));
    assert!(all.iter().all(|e| e.record.repo.as_deref() == Some("api")));
    // Every one kept `go` as its brief: an unnamed one was given `-`, so
    // the brief wasn't taken for its name.
    assert!(all.iter().all(|e| e.record.brief.as_deref() == Some("go")));
    let unnamed: Vec<_> = all
        .iter()
        .filter_map(|e| e.record.name.as_deref())
        .filter(|n| *n != "again")
        .collect();
    assert_eq!(unnamed.len(), 3, "{all:?}");
    assert!(
        unnamed.iter().all(|n| *n != "go" && *n != "-"),
        "{unnamed:?}"
    );
}
both!(start_with_no_name_is_unnamed_and_a_taken_name_still_creates);

fn messages_are_yo_messages_lines_picked_by_session(way: Way) {
    let (_t, mut local, sys) = local_with(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    // `b` gets a message from `a`, then `a` one from `x`, which yo doesn't
    // know: each only claimed, since neither sender logged sending it.
    // (Which are confirmed is the core's, and tested there.)
    for (session, from, text) in [("s-b", "a", "ping"), ("s-a", "x", "hi \"a\"")] {
        let got = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": session,
            "prompt": format!("<cross-session-message from-name=\"{from}\">\n{text}\n</cross-session-message>")});
        yo_core::events::hook(sys.clone(), None, &got.to_string());
    }
    let brief = |m: &Message| {
        let from = m.from.clone().unwrap_or_default();
        [
            from,
            m.to.clone(),
            m.via.clone(),
            m.state.clone(),
            m.text.clone(),
        ]
    };
    let line =
        |from: &str, to: &str, text: &str| [from, to, "peer", "claimed", text].map(str::to_string);
    let all: Vec<_> = local
        .messages(&MessageFilter::default())
        .unwrap()
        .iter()
        .map(brief)
        .collect();
    assert_eq!(all, [line("a", "b", "ping"), line("x", "a", "hi \"a\"")]);
    let to_b = MessageFilter {
        session: Some("b".into()),
        from: None,
    };
    let only: Vec<_> = local.messages(&to_b).unwrap().iter().map(brief).collect();
    assert_eq!(only, [line("a", "b", "ping")]);
}
both!(messages_are_yo_messages_lines_picked_by_session);

fn a_history_is_what_its_session_was_told(way: Way) {
    let (_t, mut local, sys) = local_with(way, &[("a", "api", "claude"), ("b", "api", "claude")]);
    for (session, prompt) in [
        ("s-a", "do a"),
        ("s-b", "do b"),
        (
            "s-a",
            "<cross-session-message from-name=\"b\">\nready\n</cross-session-message>",
        ),
    ] {
        let p = serde_json::json!({"hook_event_name": "UserPromptSubmit", "session_id": session,
            "prompt": prompt});
        yo_core::events::hook(sys.clone(), None, &p.to_string());
    }
    let history = local.history("a").unwrap();
    assert!(history.prompts);
    let got: Vec<_> = history
        .said
        .into_iter()
        .map(|s| (s.what, s.text, s.message.and_then(|m| m.from)))
        .collect();
    assert_eq!(
        got,
        [
            ("brief".into(), "do a".into(), None),
            ("message".into(), "ready".into(), Some("b".into())),
        ]
    );
    assert!(local.history("nobody").is_err());
}
both!(a_history_is_what_its_session_was_told);

fn a_listing_says_whether_sessions_needing_you_are_notified(way: Way) {
    let (_t, mut local, sys) = local_with(way, &[("a", "api", "claude")]);
    assert!(local.sessions(&Filter::default()).unwrap().notify);
    sys.set_env("YO_NOTIFY", "false");
    assert!(!local.sessions(&Filter::default()).unwrap().notify);
}
both!(a_listing_says_whether_sessions_needing_you_are_notified);
