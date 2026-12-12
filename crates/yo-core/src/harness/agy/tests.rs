use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::fake::{FakeSys, TempDir};

fn spec(first: Option<&str>) -> SessionSpec {
    SessionSpec {
        command: "agy --mode auto".into(),
        dir: PathBuf::from("/w/a"),
        name: "a".into(),
        id: None,
        model: Some("gemini-4-hydrogen-high".into()),
        persona: None,
        codename: "Plucky Gary".into(),
        first_message: first.map(str::to_string),
        settings: None,
        remote_control: None,
        args: Vec::new(),
    }
}

/// A conversation lock, made at unix second `at`, and (with `pid`) held by
/// a running `agy` in `cwd`.
fn conversation(sys: &FakeSys, id: &str, at: i64, running: Option<(u32, &Path)>) {
    let dir = sys.home().join(".gemini/antigravity-cli/presence");
    fs::create_dir_all(&dir).unwrap();
    let lock = dir.join(format!("{id}.lock"));
    let f = File::create(&lock).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(u64::try_from(at).unwrap()))
        .unwrap();
    if let Some((pid, cwd)) = running {
        sys.add_process(
            pid,
            "/opt/homebrew/Caskroom/antigravity-cli/1.5.30,1/antigravity",
            Some("ttys004"),
        );
        sys.set_cwd(pid, Some(cwd));
        sys.hold_open(pid, &lock);
    }
}

#[test]
fn launching_tells_it_its_codename_in_the_first_prompt() {
    let a = Agy.tui_command(&spec(Some("fix it")));
    assert_eq!(a.command, "agy --mode auto");
    assert_eq!(a.args[..3], ["--model", "gemini-4-hydrogen-high", "-i"]);
    assert_eq!(a.args.len(), 4);
    assert!(
        a.args[3].starts_with("fix it (FYI, your codename for this session is \"Plucky Gary\""),
        "{}",
        a.args[3]
    );
    // A slash command goes as it is: words after it would be its arguments.
    assert_eq!(
        Agy.tui_command(&spec(Some("/review"))).args.last().unwrap(),
        "/review"
    );
    // No brief: it's still given one, which is what starts the
    // conversation (and its lock).
    let a = Agy.tui_command(&spec(None));
    assert_eq!(
        a.args.last().unwrap(),
        "Your codename for this session is \"Plucky Gary\". Briefly introduce yourself by codename, then wait for instructions."
    );
    // No model: no --model.
    let mut s = spec(Some("hi"));
    s.model = None;
    assert_eq!(Agy.tui_command(&s).args[0], "-i");
}

#[test]
fn resuming_passes_the_conversation_and_message() {
    let mut s = spec(Some("and now?"));
    s.args = vec!["--settings".into(), "{}".into()];
    assert_eq!(
        Agy.resume_command("0a1b-c", &s).args,
        [
            "--conversation",
            "0a1b-c",
            "--settings",
            "{}",
            "--model",
            "gemini-4-hydrogen-high",
            "-i",
            "and now?"
        ],
        "the message as it is: the conversation knows its codename"
    );
    let a = Agy.resume_command("0a1b-c", &spec(None));
    assert_eq!(
        a.args,
        [
            "--conversation",
            "0a1b-c",
            "--model",
            "gemini-4-hydrogen-high"
        ]
    );
}

#[test]
fn only_models_are_available() {
    assert_eq!(
        Agy.capabilities(),
        Capabilities {
            models: true,
            ..Capabilities::default()
        }
    );
    assert_eq!(Agy.ids(), IdPolicy::Reported);
    assert_eq!(Agy.program(), "antigravity");
    assert!(Agy.background().is_none() && Agy.relay().is_none());
    assert!(Agy.quit_keys().is_none());
}

#[test]
fn live_sessions_are_the_locks_agy_holds() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    assert!(Agy.live(&sys).is_empty(), "no store at all");
    // Quitting leaves a lock nobody holds; a pid that's no longer agy
    // doesn't count.
    conversation(&sys, "quit", 100, None);
    conversation(&sys, "bbb", 100, Some((20, Path::new("/w/b"))));
    conversation(&sys, "aaa", 100, Some((10, Path::new("/w/a"))));
    conversation(&sys, "ccc", 100, Some((30, Path::new("/w/c"))));
    sys.add_process(30, "zsh", Some("ttys021"));
    let got: Vec<(String, u32, PathBuf)> = Agy
        .live(&sys)
        .into_iter()
        .map(|l| (l.id, l.pid, l.cwd))
        .collect();
    assert_eq!(
        got,
        [
            ("aaa".into(), 10, "/w/a".into()),
            ("bbb".into(), 20, "/w/b".into()),
        ]
    );
    // Run through the link, Linux names it `agy`.
    sys.add_process(30, "agy", Some("ttys021"));
    assert_eq!(Agy.live(&sys).len(), 3);
    // Where a running one is.
    assert_eq!(Agy.session_cwd(&sys, "aaa"), Some("/w/a".into()));
    assert_eq!(Agy.session_cwd(&sys, "quit"), None);
}

#[test]
fn a_live_sessions_activity_is_its_conversations_last_write() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    conversation(&sys, "aaa", 100, Some((10, Path::new("/w/a"))));
    let l = Agy.live(&sys).remove(0);
    assert_eq!(
        (l.updated_at, l.focus.activity),
        (0, None),
        "no conversation yet"
    );
    let db = t.path().join(".gemini/antigravity-cli/conversations");
    fs::create_dir_all(&db).unwrap();
    File::create(db.join("aaa.db"))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_millis(1_795_971_721_500))
        .unwrap();
    let l = Agy.live(&sys).remove(0);
    assert_eq!(l.updated_at, 1_795_971_721_500);
    assert_eq!(l.focus.activity, Some(1_795_971_721));
    assert_eq!(l.status, None, "agy doesn't say");
}

#[test]
fn the_late_id_is_the_conversation_running_where_it_launched() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let (wt, other) = (t.path().join("wt"), t.path().join("other"));
    fs::create_dir_all(&wt).unwrap();
    fs::create_dir_all(&other).unwrap();
    let since = 1_000_000;
    let got = |taken: &[&str]| {
        let taken: Vec<String> = taken.iter().map(|s| s.to_string()).collect();
        let l = Launch {
            dir: &wt,
            since,
            codename: "Plucky Gary",
        };
        Agy.reported_id(&sys, &l, &taken)
    };
    // Before the launch (an older conversation resumed there), another
    // worktree's (launched at the same moment), one that's quit: none.
    conversation(&sys, "before", since - 600, Some((10, &wt)));
    conversation(&sys, "beside", since + 5, Some((11, &other)));
    conversation(&sys, "quit", since + 5, None);
    assert_eq!(got(&[]), None, "nothing is this launch's yet");
    // Two there since: the earlier first, each to one record.
    conversation(&sys, "second", since + 30, Some((13, &wt)));
    conversation(&sys, "first", since + 2, Some((12, &wt)));
    assert_eq!(got(&[]).as_deref(), Some("first"));
    assert_eq!(got(&["first"]).as_deref(), Some("second"));
    assert_eq!(got(&["first", "second"]), None);
    // A clock a little behind still counts.
    conversation(&sys, "early", since - 30, Some((14, &wt)));
    assert_eq!(got(&[]).as_deref(), Some("early"));
}

#[test]
fn in_one_checkout_the_codename_on_its_command_line_says_whose_it_is() {
    let t = TempDir::new().unwrap();
    let sys = FakeSys::new(t.path());
    let dir = t.path().join("checkout");
    fs::create_dir_all(&dir).unwrap();
    let since = 1_000_000;
    let got = |codename: &str, since: i64, taken: &[&str]| {
        let taken: Vec<String> = taken.iter().map(|s| s.to_string()).collect();
        let l = Launch {
            dir: &dir,
            since,
            codename,
        };
        Agy.reported_id(&sys, &l, &taken)
    };
    let told = |pid: u32, codename: &str| {
        let mut s = spec(Some("hi"));
        s.codename = codename.into();
        sys.set_command(pid, &Agy.tui_command(&s).line());
    };
    // Plucky Gary's session quit early; a later one (`--here` again) runs
    // in the same checkout, telling Sleepy Osprey: not Gary's.
    conversation(&sys, "later", since + 300, Some((20, &dir)));
    told(20, "Sleepy Osprey");
    assert_eq!(got("Plucky Gary", since, &[]), None);
    assert_eq!(
        got("Sleepy Osprey", since + 300, &[]).as_deref(),
        Some("later")
    );
    // A person's own agy there, with no codename, after the minute a
    // launch's lock takes: not Gary's either.
    conversation(&sys, "theirs", since + 100, Some((21, &dir)));
    sys.set_command(21, "agy");
    assert_eq!(got("Plucky Gary", since, &[]), None);
    // Gary's own, however slow it was to start, before anything without
    // a codename made in its minute.
    conversation(&sys, "gary", since + 200, Some((22, &dir)));
    told(22, "Plucky Gary");
    conversation(&sys, "untold", since + 10, Some((23, &dir)));
    sys.set_command(23, "agy -i /review");
    assert_eq!(got("Plucky Gary", since, &[]).as_deref(), Some("gary"));
    assert_eq!(
        got("Plucky Gary", since, &["gary"]).as_deref(),
        Some("untold"),
        "a launch whose slash command couldn't be told falls back to its minute"
    );
}

#[test]
fn the_codename_told_is_read_back_from_the_command_line() {
    for brief in [Some("fix it"), None] {
        let line = Agy.tui_command(&spec(brief)).line();
        assert_eq!(told_in(&line), Some("Plucky Gary"), "{line}");
    }
    assert_eq!(
        told_in(&Agy.tui_command(&spec(Some("/review"))).line()),
        None
    );
    assert_eq!(told_in("agy --conversation x"), None);
}

#[test]
fn the_first_message_without_a_codename_is_the_brief() {
    assert_eq!(first_message(Some("do it"), ""), "do it");
    assert_eq!(
        first_message(None, ""),
        "Briefly introduce yourself, then wait for instructions."
    );
    assert!(first_message(Some(""), "X").contains("\"X\""));
}
