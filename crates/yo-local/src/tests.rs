use std::fs;
use std::sync::Arc;

use yo_core::fake::{FakeSys, TempDir};
use yo_core::runner::DryLaunch;

use super::*;

/// A ledger of `(name, repo, harness)` sessions, `a` of them running as
/// Claude (pid 41, in ttys003) and waiting on a permission prompt. Repo
/// `api` is on GitHub, where `a`'s branch has a merged PR.
fn local(sessions: &[(&str, &str, &str)]) -> (TempDir, Local) {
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
        let rec = serde_json::json!({
            "worktree": dir, "sessionId": format!("s-{name}"), "name": name,
            "repo": repo, "harness": harness, "brief": format!("do {name}"),
        });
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
    let ctx = Ctx::load(sys, home).unwrap();
    (t, Local::new(ctx, Box::new(DryLaunch)))
}

#[test]
fn sessions_are_yo_sessions_rows_filtered_with_what_there_is_to_filter_by() {
    let (_t, mut local) = local(&[
        ("b", "web", "codex"),
        ("a", "api", "claude"),
        ("c", "api", "claude"),
    ]);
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
}

#[test]
fn focus_brings_a_running_session_forward_and_refuses_a_stopped_one() {
    let (_t, mut local) = local(&[("a", "api", "claude"), ("b", "api", "claude")]);
    let done = local.focus("a").unwrap();
    assert_eq!(done.notes, ["dry focus: /dev/ttys003"]);
    let err = local.focus("b").unwrap_err();
    assert_eq!(err.0, "b isn't running (yo resume b reopens it)");
    let err = local.focus("nope").unwrap_err();
    assert_eq!(err.0, "no session 'nope' in the ledger");
}
