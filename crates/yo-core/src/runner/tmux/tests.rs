use super::*;
use crate::fake::{FAKE_PID, FakeSys, failed};
use crate::harness::Argv;
use crate::ledger::Key;

fn tmux(socket: Option<&str>) -> Tmux {
    Tmux {
        settings: Settings {
            socket: socket.map(str::to_string),
        },
        window_mode: WindowMode::Tab,
    }
}

fn spec(window: WindowChoice) -> LaunchSpec {
    LaunchSpec {
        dir: "/w/a b".into(),
        title: "[api] #H it's x;".into(),
        argv: Argv {
            env: vec![("YO_SESSION_KEY".into(), "wt-k".into())],
            command: "claude".into(),
            args: vec!["--name".into(), "n".into()],
        },
        window,
        runner: RunnerKind::Tmux,
        group: "yo".into(),
        record: Some(Key("wt-k".into())),
        reuse: false,
    }
}

/// The launch line as it's typed: clear of keys already pressed, and with
/// its Enter (#230).
const TYPED: &str = "\u{15}\u{15}cd '/w/a b' && YO_SESSION_KEY='wt-k' claude --name n\r";

/// The tmux commands run, each as its arguments.
fn ran(sys: &FakeSys) -> Vec<Vec<String>> {
    sys.calls()
        .into_iter()
        .filter(|c| c.program == "tmux")
        .map(|c| c.args)
        .collect()
}

fn has(sys: &FakeSys, args: &[&str]) -> bool {
    ran(sys).iter().any(|a| a == args)
}

fn no_server() -> Output {
    Output {
        status: Some(1),
        stdout: Vec::new(),
        stderr: b"no server running on /tmp/tmux-501/default\n".to_vec(),
        timed_out: false,
    }
}

fn panes(sys: &FakeSys, lines: &str) {
    sys.answer_ok("tmux", &["list-panes", "-a", "-F", PANES], lines);
}

/// A client attached, so a launch or focus can be shown.
fn a_client(sys: &FakeSys) {
    sys.answer_ok(
        "tmux",
        &["list-clients", "-F", "#{client_activity}\t#{client_name}"],
        "100\t/dev/ttys050\n200\t/dev/ttys051\n",
    );
}

/// Answers every command `launch` runs once the window is open.
fn launched_ok(sys: &FakeSys) {
    for args in [
        &["rename-window", "-t", "@3", "--", "[api] ##H it's x\\;"][..],
        &[
            "set-option",
            "-w",
            "-t",
            "@3",
            "@yo-title",
            "[api] ##H it's x\\;",
        ],
        &["set-option", "-p", "-t", "%12", "@yo-session", "wt-k"],
        &["split-window", "-d", "-h", "-t", "%12", "-c", "/w/a b"],
        &["send-keys", "-t", "%12", "-l", "--", TYPED],
        &["select-window", "-t", "%12"],
        &["select-pane", "-t", "%12"],
        &["switch-client", "-c", "/dev/ttys051", "-t", "%12"],
    ] {
        sys.answer_ok("tmux", args, "");
    }
}

#[test]
fn a_window_in_the_group_s_session_with_a_shell_beside_it() {
    let sys = FakeSys::new("/h");
    sys.answer_ok(
        "tmux",
        &[
            "new-window",
            "-t",
            "=yo:",
            "-n",
            "[api] ##H it's x\\;",
            "-c",
            "/w/a b",
            "-P",
            "-F",
            OPENED,
        ],
        "@3\t%12\tyo\n",
    );
    launched_ok(&sys);
    a_client(&sys);
    let got = tmux(None)
        .launch(&sys, &spec(WindowChoice::Config))
        .unwrap();
    assert_eq!(
        got,
        Launched::Opened {
            opened: "tmux window '[api] #H it's x;' in the 'yo' session (the session in the left pane, shell in right)".into(),
            warnings: vec![],
            tab: Some("@3".into()),
        }
    );
    // Titled and marked, split, typed, then shown by the client used last.
    let order: Vec<String> = ran(&sys).iter().map(|a| a.join(" ")).collect();
    let at = |s: &str| order.iter().position(|o| o.starts_with(s)).unwrap();
    assert!(at("rename-window") < at("split-window"));
    assert!(at("split-window") < at("send-keys"));
    assert!(at("send-keys") < at("switch-client"));
    // The line and its Enter in one go: no key lands between them (#230).
    assert_eq!(
        order.iter().filter(|o| o.starts_with("send-keys")).count(),
        1
    );
    assert!(has(
        &sys,
        &["set-option", "-p", "-t", "%12", "@yo-session", "wt-k"]
    ));
    assert!(has(
        &sys,
        &["switch-client", "-c", "/dev/ttys051", "-t", "%12"]
    ));
    // Nothing started a server.
    assert!(sys.calls().iter().all(|c| c.program != "env"));
}

#[test]
fn with_no_session_it_starts_one_with_a_clean_environment() {
    let sys = FakeSys::new("/h");
    for (k, v) in [
        ("PATH", "/bin"),
        ("HOME", "/h"),
        ("LC_ALL", "C"),
        ("YO_CONFIG", "/s/c.json"),
        ("YO_SESSION_KEY", "another's"),
        ("CLAUDE_CODE_SESSION_ID", "another's"),
        ("CLAUDECODE", "1"),
        ("CODEX_THREAD_ID", "another's"),
        ("ITERM_SESSION_ID", "w0t0p0:X"),
        ("CLAUDE_CONFIG_DIR", "/c"),
    ] {
        sys.set_env(k, v);
    }
    // new-window fails (no answer), and there's no such session.
    sys.answer("tmux", &["has-session", "-t", "=yo"], no_server());
    let made = [
        "-i",
        // Where a harness's config is: named by the harness.
        "CLAUDE_CONFIG_DIR=/c",
        "HOME=/h",
        "LC_ALL=C",
        "PATH=/bin",
        "YO_CONFIG=/s/c.json",
        "tmux",
        "new-session",
        "-d",
        "-s",
        "yo",
        "-n",
        "[api] ##H it's x\\;",
        "-c",
        "/w/a b",
        "-P",
        "-F",
        OPENED,
    ];
    sys.answer_ok("env", &made, "@0\t%0\tyo\n");
    for args in [
        &["rename-window", "-t", "@0", "--", "[api] ##H it's x\\;"][..],
        &["send-keys", "-t", "%0", "-l", "--", TYPED],
    ] {
        sys.answer_ok("tmux", args, "");
    }
    let got = tmux(None).launch(&sys, &spec(WindowChoice::Tab)).unwrap();
    let Launched::Opened { tab, warnings, .. } = got else {
        panic!("{got:?}")
    };
    assert_eq!(tab.as_deref(), Some("@0"));
    // No client to show it: says how to see it.
    assert_eq!(
        warnings,
        [
            "couldn't split a pane for the shell",
            "no tmux client is attached to show it; see it with: tmux attach -t yo"
        ]
    );
}

#[test]
fn its_own_window_is_a_session_of_its_own() {
    let sys = FakeSys::new("/h");
    sys.set_env("PATH", "/bin");
    let made = [
        "-i",
        "PATH=/bin",
        "tmux",
        "-L",
        "work",
        "new-session",
        "-d",
        "-n",
        "[api] ##H it's x\\;",
        "-c",
        "/w/a b",
        "-P",
        "-F",
        OPENED,
    ];
    sys.answer_ok("env", &made, "@5\t%9\t4\n");
    let got = tmux(Some("work"))
        .launch(&sys, &spec(WindowChoice::Window))
        .unwrap_err();
    // It opened, but the fake typed nothing: said, not hidden.
    assert!(
        got.to_string()
            .contains("opened tmux window @5, but couldn't type the command"),
        "{got}"
    );
    assert!(ran(&sys).iter().all(|a| a[..2] == ["-L", "work"]));
    assert!(ran(&sys).iter().all(|a| a[2] != "new-window"));
}

#[test]
fn the_server_is_the_one_yo_runs_in_else_the_setting() {
    let sys = FakeSys::new("/h");
    assert!(tmux(None).server(&sys).is_empty());
    assert_eq!(tmux(Some("work")).server(&sys), ["-L", "work"]);
    assert_eq!(tmux(Some("/s/sock")).server(&sys), ["-S", "/s/sock"]);
    sys.set_env("TMUX", "/tmp/tmux-501/default,123,0");
    assert_eq!(
        tmux(Some("work")).server(&sys),
        ["-S", "/tmp/tmux-501/default"]
    );
}

#[test]
fn its_own_pane_only_inside_tmux() {
    let sys = FakeSys::new("/h");
    sys.set_env("TMUX_PANE", "%4");
    assert_eq!(own_pane(&sys), None);
    sys.set_env("TMUX", "/tmp/tmux-501/default,123,0");
    assert_eq!(own_pane(&sys).as_deref(), Some("%4"));
    sys.set_env("TMUX_PANE", "%4;x");
    assert_eq!(own_pane(&sys), None);
    // tmux is the inner runner: inside tmux in iTerm, the pane is tmux's.
    sys.set_env("TMUX_PANE", "%4");
    sys.set_env("ITERM_SESSION_ID", "w0t0p0:X");
    let found = RunnerKind::ALL
        .iter()
        .find_map(|&k| k.own_pane(&sys).map(|p| (k, p)));
    assert_eq!(found, Some((RunnerKind::Tmux, "%4".into())));
}

#[test]
fn ids_are_tmux_s() {
    assert!(valid_tab("@3"));
    assert!(RunnerKind::Tmux.valid_tab("@31"));
    for bad in ["", "@", "%3", "3", "@3;", "@3 ", "@-1", "pty-W/3"] {
        assert!(!valid_tab(bad), "{bad}");
    }
    assert!(valid_pane("%12"));
    assert!(!valid_pane("@12"));
}

#[test]
fn a_format_is_taken_as_it_is() {
    assert_eq!(
        unformatted("fix #12 #{pane_id} ##"),
        "fix ##12 ##{pane_id} ####"
    );
    assert_eq!(unformatted("x #;"), "x ##\\;");
}

#[test]
fn a_trailing_semicolon_is_escaped() {
    assert_eq!(literal("a; b"), "a; b");
    assert_eq!(literal("x;"), "x\\;");
    assert_eq!(literal("x\\;"), "x\\\\;");
    assert_eq!(literal(""), "");
}

#[test]
fn its_tabs_are_every_pane_and_none_with_no_server() {
    let sys = FakeSys::new("/h");
    panes(
        &sys,
        "/dev/ttys003\t%1\t@1\tyo\t11\twt-k\tfeat\n\
         /dev/ttys004\t%2\t@1\tyo\t12\t\tfeat\n\
         /dev/ttys005\t%3\t@2\tyo\t13\t\t\n\
         junk\n",
    );
    let t = tmux(None).tabs(&sys).unwrap();
    assert_eq!(t.ttys, ["/dev/ttys003", "/dev/ttys004", "/dev/ttys005"]);
    assert_eq!(t.tabs, ["@1", "@2"]);
    assert_eq!(t.panes[0].title, "feat");
    assert_eq!(t.panes[2].title, "");

    // With no server, nothing runs in tmux; failing otherwise, it can't say.
    let sys = FakeSys::new("/h");
    sys.answer("tmux", &["list-panes", "-a", "-F", PANES], no_server());
    assert_eq!(tmux(None).tabs(&sys), Some(Tabs::default()));
    let sys = FakeSys::new("/h");
    sys.answer("tmux", &["list-panes", "-a", "-F", PANES], failed(1));
    assert_eq!(tmux(None).tabs(&sys), None);
}

#[test]
fn a_session_shown_nowhere_is_gone() {
    let shown = Tabs {
        ttys: vec!["/dev/ttys003".into()],
        tabs: vec!["@1".into()],
        panes: vec![Pane {
            tty: "/dev/ttys003".into(),
            tab: "@1".into(),
            title: "feat".into(),
        }],
    };
    let k = RunnerKind::Tmux;
    assert_eq!(
        k.tab_of(Some(&shown), None, Some("/dev/ttys009")),
        Tab::Gone
    );
    assert_eq!(
        k.tab_of(Some(&shown), None, Some("/dev/ttys003")),
        Tab::Held
    );
    let at = |tty| Sought {
        tab: "@1",
        tty,
        title: Some("feat"),
    };
    assert_eq!(k.seen(&shown, &at(Some("/dev/ttys003"))), Seen::InView);
    assert_eq!(k.undo_window(), Duration::ZERO);
    assert_eq!(k.tabless_why(), None);
}

#[test]
fn typing_finds_the_pane_by_its_terminal() {
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys003\t%1\t@1\tyo\t11\t\tfeat\n");
    for args in [
        &["send-keys", "-t", "%1", "-l", "--", "\u{15}"][..],
        &["send-keys", "-t", "%1", "-l", "--", "/quit"],
        &["send-keys", "-t", "%1", "Enter"],
    ] {
        sys.answer_ok("tmux", args, "");
    }
    let t = tmux(None);
    assert_eq!(
        t.type_line(&sys, "/dev/ttys003", "\u{15}", "/quit"),
        Typed::Yes
    );
    // Each part on its own, with a pause: a TUI reads a burst as a paste.
    assert_eq!(sys.slept(), [CLEAR_PAUSE, ENTER_PAUSE]);
    assert_eq!(
        t.type_line(&sys, "/dev/ttys009", "", "/quit"),
        Typed::NotFound
    );
}

#[test]
fn focus_has_a_client_show_it_or_says_how_to_see_it() {
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys003\t%1\t@1\tyo\t11\t\tfeat\n");
    a_client(&sys);
    sys.answer_ok(
        "tmux",
        &["switch-client", "-c", "/dev/ttys051", "-t", "%1"],
        "",
    );
    let t = tmux(None);
    assert_eq!(
        t.focus(&sys, "/dev/ttys003", None, None).unwrap(),
        Focused::Yes
    );
    assert!(has(&sys, &["select-window", "-t", "%1"]));

    let sys = FakeSys::new("/h");
    sys.answer_ok(
        "tmux",
        &["-L", "w s", "list-panes", "-a", "-F", PANES],
        "/dev/ttys003\t%1\t@1\tyo\t11\t\tfeat\n",
    );
    sys.answer_ok(
        "tmux",
        &[
            "-L",
            "w s",
            "list-clients",
            "-F",
            "#{client_activity}\t#{client_name}",
        ],
        "",
    );
    assert_eq!(
        tmux(Some("w s"))
            .focus(&sys, "/dev/ttys003", None, Some("hi"))
            .unwrap(),
        Focused::NoClient {
            attach: "tmux -L 'w s' attach -t yo".into()
        }
    );
    // The message is typed all the same.
    assert!(has(
        &sys,
        &["-L", "w s", "send-keys", "-t", "%1", "-l", "--", "hi"]
    ));

    // And before its window is shown, so keys pressed meanwhile stay where
    // the person is (#230).
    let order: Vec<String> = ran(&sys).iter().map(|a| a.join(" ")).collect();
    let at = |s: &str| order.iter().position(|o| o.contains(s)).unwrap();
    assert!(at("send-keys") < at("select-window"), "{order:?}");

    // Inside tmux, yo's own client.
    let sys = FakeSys::new("/h");
    sys.set_env("TMUX", "/s/t,1,0");
    sys.set_env("TMUX_PANE", "%7");
    panes_on(&sys, "/s/t", "/dev/ttys003\t%1\t@1\tyo\t11\t\tfeat\n");
    sys.answer_ok("tmux", &["-S", "/s/t", "switch-client", "-t", "%1"], "");
    assert_eq!(
        tmux(None)
            .focus(&sys, "/dev/ttys003", Some("@1"), None)
            .unwrap(),
        Focused::Yes
    );

    // Not by its window alone: a session tmux doesn't list isn't in tmux.
    let sys = FakeSys::new("/h");
    panes(&sys, "");
    assert_eq!(
        tmux(None)
            .focus(&sys, "/dev/ttys003", Some("@1"), None)
            .unwrap(),
        Focused::NotFound
    );
    assert!(!has(&sys, &["select-window", "-t", "@1"]));
}

fn panes_on(sys: &FakeSys, socket: &str, lines: &str) {
    sys.answer_ok(
        "tmux",
        &["-S", socket, "list-panes", "-a", "-F", PANES],
        lines,
    );
}

#[test]
fn closing_by_pane_then_by_window() {
    let sys = FakeSys::new("/h");
    let t = tmux(None);
    sys.answer_ok("tmux", &["kill-window", "-t", "%4"], "");
    assert!(t.close_own_tab(&sys, "%4", Some("@2")));
    assert!(!has(&sys, &["kill-window", "-t", "@2"]));

    let sys = FakeSys::new("/h");
    assert!(t.close_own_tab(&sys, "%4", Some("@2")));
    assert!(has(&sys, &["kill-window", "-t", "@2"]));

    let sys = FakeSys::new("/h");
    assert!(t.close_tab(&sys, "@2"));
    assert_eq!(ran(&sys), [["kill-window", "-t", "@2"]]);
}

#[test]
fn titles_are_the_window_s_name_and_option() {
    let sys = FakeSys::new("/h");
    let t = tmux(None);
    sys.answer_ok("tmux", &["rename-window", "-t", "%4", "--", "-new"], "");
    sys.answer_ok(
        "tmux",
        &["set-option", "-w", "-t", "%4", "@yo-title", "-new"],
        "",
    );
    assert!(t.retitle_own(&sys, "%4", "-new").unwrap());
    sys.answer_ok(
        "tmux",
        &["display-message", "-p", "-t", "%4", "#{@yo-title}"],
        "-new\n",
    );
    assert_eq!(t.own_title(&sys, "%4").as_deref(), Some("-new"));
    sys.answer_ok(
        "tmux",
        &["display-message", "-p", "-t", "%4", "#{window_id}"],
        "@2\n",
    );
    assert_eq!(t.own_tab(&sys, "%4").as_deref(), Some("@2"));
    t.mark_own(&sys, "%4", "id-x");
    assert!(has(
        &sys,
        &["set-option", "-p", "-t", "%4", "@yo-session", "id-x"]
    ));
    // No pane: nothing retitled.
    assert!(!t.retitle_own(&sys, "%5", "x").unwrap());
}

fn resuming() -> LaunchSpec {
    LaunchSpec {
        reuse: true,
        ..spec(WindowChoice::Config)
    }
}

#[test]
fn a_resume_reuses_the_idle_pane_it_ran_in() {
    let sys = FakeSys::new("/h");
    // The first marked pane is busy; the second is at its shell.
    panes(
        &sys,
        "/dev/ttys001\t%1\t@1\tyo\t11\twt-k\tfeat\n\
         /dev/ttys009\t%9\t@9\tyo\t91\tother\tother\n\
         /dev/ttys002\t%2\t@2\tyo\t21\twt-k\tfeat\n",
    );
    sys.add_process(11, "-zsh", Some("ttys001"));
    sys.add_child(12, "vim", Some("ttys001"), 11);
    sys.set_foreground("ttys001", 12);
    sys.add_process(21, "-zsh", Some("ttys002"));
    sys.set_foreground("ttys002", 21);
    sys.add_process(91, "-zsh", Some("ttys009"));
    sys.set_foreground("ttys009", 91);
    for args in [
        &["send-keys", "-t", "%2", "C-c"][..],
        &["send-keys", "-t", "%2", "-l", "--", TYPED],
    ] {
        sys.answer_ok("tmux", args, "");
    }
    assert_eq!(
        tmux(None).launch(&sys, &resuming()).unwrap(),
        Launched::Reused {
            here: false,
            tab: Some("@2".into()),
        }
    );
    assert!(has(
        &sys,
        &["rename-window", "-t", "%2", "--", "[api] ##H it's x\\;"]
    ));
    assert!(!has(&sys, &["send-keys", "-t", "%1", "C-c"]));
    assert!(!ran(&sys).iter().any(|a| a[0] == "new-window"));
}

#[test]
fn a_busy_pane_gets_a_new_window_instead() {
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys001\t%1\t@1\tyo\t11\twt-k\tfeat\n");
    sys.add_process(11, "-zsh", Some("ttys001"));
    sys.add_child(12, "claude", Some("ttys001"), 11);
    sys.set_foreground("ttys001", 12);
    let _ = tmux(None).launch(&sys, &resuming());
    assert!(!has(&sys, &["send-keys", "-t", "%1", "C-c"]));
    assert!(ran(&sys).iter().any(|a| a[0] == "new-window"));
}

#[test]
fn a_pane_whose_shell_was_replaced_is_not_free() {
    // `exec ssh host` in a marked pane: its own process is in the
    // foreground, but it isn't a shell, so nothing's typed into it.
    for comm in ["ssh", "su", "vim"] {
        let sys = FakeSys::new("/h");
        panes(&sys, "/dev/ttys001\t%1\t@1\tyo\t11\twt-k\tfeat\n");
        sys.add_process(11, comm, Some("ttys001"));
        sys.set_foreground("ttys001", 11);
        let _ = tmux(None).launch(&sys, &resuming());
        assert!(!has(&sys, &["send-keys", "-t", "%1", "C-c"]), "{comm}");
        assert!(ran(&sys).iter().any(|a| a[0] == "new-window"), "{comm}");
    }
    // `$SHELL`, whatever it's called, and a shell under a path, are shells.
    for (comm, shell) in [("nu", "/opt/bin/nu"), ("/bin/bash", "")] {
        let sys = FakeSys::new("/h");
        sys.set_env("SHELL", shell);
        sys.add_process(11, comm, Some("ttys001"));
        assert!(is_shell(&sys, 11), "{comm}");
    }
}

#[test]
fn from_the_pane_itself_the_command_waits_for_yo_to_exit() {
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys001\t%1\t@1\tyo\t11\twt-k\tfeat\n");
    sys.add_process(11, "-zsh", Some("ttys001"));
    sys.add_child(FAKE_PID, "yo", Some("ttys001"), 11);
    sys.set_foreground("ttys001", FAKE_PID);
    assert_eq!(
        tmux(None).launch(&sys, &resuming()).unwrap(),
        Launched::Reused {
            here: true,
            tab: Some("@1".into()),
        }
    );
    let spawned = sys.spawned();
    assert_eq!(spawned[0].program, "/opt/yo/bin/yo");
    assert_eq!(
        spawned[0].args[..6],
        [
            "_type-in-pane",
            "--runner=tmux",
            "--",
            &FAKE_PID.to_string(),
            "/dev/ttys001",
            "%1"
        ]
    );
    assert!(!has(&sys, &["send-keys", "-t", "%1", "C-c"]));
}

#[test]
fn typing_once_free_waits_for_the_shell() {
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys001\t%1\t@1\tyo\t11\twt-k\tfeat\n");
    sys.add_process(11, "-zsh", Some("ttys001"));
    sys.set_foreground("ttys001", 11);
    sys.answer_ok("tmux", &["send-keys", "-t", "%1", "C-c"], "");
    sys.answer_ok(
        "tmux",
        &[
            "send-keys",
            "-t",
            "%1",
            "-l",
            "--",
            "\u{15}\u{15}cd /x && claude\r",
        ],
        "",
    );
    let r = Retype {
        pane: "%1".into(),
        title: "feat".into(),
        marker: "yo".into(),
        line: "cd /x && claude".into(),
    };
    // yo (not in the fake's table) has exited; the shell is back.
    assert!(RunnerKind::Tmux.type_when_free(&sys, 4242, "/dev/ttys001", &r));
    // Another pane on that terminal: nothing typed.
    let sys = FakeSys::new("/h");
    panes(&sys, "/dev/ttys001\t%3\t@1\tyo\t11\twt-k\tfeat\n");
    sys.add_process(11, "-zsh", Some("ttys001"));
    sys.set_foreground("ttys001", 11);
    assert!(!RunnerKind::Tmux.type_when_free(&sys, 4242, "/dev/ttys001", &r));
    assert!(!has(&sys, &["send-keys", "-t", "%1", "C-c"]));
}

#[test]
fn settings_come_from_the_file_or_the_environment() {
    let d: DefaultsCfg = serde_json::from_str(r#"{"tmuxSocket": "work"}"#).unwrap();
    let file = |_: &str, f: &Option<Text>| f.as_ref().map(|t| t.0.clone());
    assert_eq!(
        Settings::read(&d, &file).unwrap().socket.as_deref(),
        Some("work")
    );
    let env = |v: &str, _: &Option<Text>| (v == "YO_TMUX_SOCKET").then(String::new);
    assert_eq!(Settings::read(&d, &env).unwrap().socket, None);
}
