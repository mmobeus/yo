//! `yo setup`'s plans, and running them, under a temporary `HOME`.

use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;
use crate::fake::{FakeSys, TempDir, ok};
use crate::runner::iterm;

struct T {
    _dir: TempDir,
    home: PathBuf,
    sys: FakeSys,
}

impl T {
    fn new() -> T {
        let dir = TempDir::new().unwrap();
        let home = dir.path().to_path_buf();
        let sys = FakeSys::new(&home);
        for tool in ["git", "jq", "gh"] {
            sys.answer_ok(tool, &["--version"], "1");
        }
        T {
            _dir: dir,
            home,
            sys,
        }
    }

    fn paths(&self) -> Paths {
        Paths::new(&self.sys)
    }

    fn plan(&self, opts: &SetupOpts) -> SetupPlan {
        plan(&self.sys, &self.paths(), opts).unwrap()
    }

    fn run(&self, opts: &SetupOpts) -> SetupPlan {
        let p = self.plan(opts);
        execute(&self.sys, &p, &mut |_| {}).unwrap();
        p
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.p(rel)).unwrap()
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.p(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn link(&self, rel: &str, to: &str) {
        let p = self.p(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        symlink(to, p).unwrap();
    }

    /// A yo checkout's `claude/` and `codex/` files, under `rel`.
    fn checkout(&self, rel: &str) -> PathBuf {
        for f in [
            "claude/settings.json",
            "claude/statusline.sh",
            "claude/skills/yo-adopt/SKILL.md",
            "claude/skills/yo-down/SKILL.md",
            "claude/skills/yo-title/SKILL.md",
            "codex/skills/yo-adopt/SKILL.md",
            "codex/skills/yo-down/SKILL.md",
            "codex/skills/yo-title/SKILL.md",
        ] {
            self.write(&format!("{rel}/{f}"), "x");
        }
        self.p(rel)
    }

    /// iTerm's preferences, as the prefs script prints them.
    fn workgroups(&self, groups: &str) {
        let v = serde_json::json!({ "peer": false, "workgroups": groups });
        self.sys
            .answer_ok("osascript", &["-l", "JavaScript", "-"], &v.to_string());
    }
}

fn copy() -> SetupOpts {
    SetupOpts::default()
}

const DOWN: &str = ".claude/skills/yo-down";
const LAYER: &str = ".config/yo/claude-settings.json";
const STATUS: &str = ".config/yo/statusline.sh";

/// Each step, in short: what it does, and to which path under HOME.
fn said(t: &T, p: &SetupPlan) -> Vec<String> {
    let rel = |p: &Path| {
        p.strip_prefix(&t.home)
            .map_or_else(|_| p.display().to_string(), |r| r.display().to_string())
    };
    p.steps
        .iter()
        .map(|s| match s {
            Step::Keep { path, why } => format!("keep {} {why:?}", rel(path)),
            Step::Backup { path, copy, .. } => format!("backup {} copy={copy}", rel(path)),
            Step::Remove { path, why } => format!(
                "remove {} {}",
                rel(path),
                match why {
                    Removed::Link { .. } => "link",
                    Removed::Forced { .. } => "forced",
                    Removed::Copy => "copy",
                    Removed::Dangling { .. } => "dangling",
                    Removed::OldYo { .. } => "old-yo",
                }
            ),
            Step::Copy(b) => format!("copy {}", rel(&b.dest)),
            Step::Link { path, to } => format!("link {} -> {}", rel(path), rel(to)),
            Step::Write { path, what, .. } => format!(
                "write {} {}",
                rel(path),
                match what {
                    Wrote::Config { .. } => "config",
                    Wrote::Settings => "settings",
                    Wrote::Merged { .. } => "merged",
                    Wrote::Unmerged { .. } => "unmerged",
                    Wrote::Hook { .. } => "hook",
                    Wrote::Unhook { .. } => "unhook",
                    Wrote::Mcp { .. } => "mcp",
                    Wrote::Unmcp { .. } => "unmcp",
                }
            ),
            Step::Runner(SetupStep::Iterm(iterm::SetupStep::Workgroup { change, .. })) => {
                format!("workgroup {change:?}")
            }
            Step::Runner(SetupStep::Iterm(iterm::SetupStep::Present)) => "workgroup-present".into(),
            Step::Manifest { contents, .. } => format!("manifest {}", contents.is_some()),
        })
        .collect()
}

/// yo's workgroup step among `steps`, if any.
fn workgroup(steps: &[Step]) -> Option<&iterm::SetupStep> {
    steps.iter().find_map(|s| match s {
        Step::Runner(SetupStep::Iterm(w @ iterm::SetupStep::Workgroup { .. })) => Some(w),
        _ => None,
    })
}

#[test]
fn a_fresh_install_copies_everything_and_a_second_run_does_nothing() {
    let t = T::new();
    let p = t.run(&copy());
    assert!(p.notes.is_empty(), "{:?}", p.notes);
    assert_eq!(
        said(&t, &p),
        [
            "copy .config/yo/claude-settings.json",
            "copy .config/yo/statusline.sh",
            "copy .claude/skills/yo-adopt",
            "copy .claude/skills/yo-down",
            "copy .claude/skills/yo-title",
            "write .config/yo/config.json config",
            "manifest true",
        ]
    );
    assert!(t.read(LAYER).contains("statusLine"));
    assert!(t.read(&format!("{DOWN}/SKILL.md")).contains("yo-down"));
    let mode = fs::metadata(t.p(STATUS)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    // No checkout to name: no repos yet.
    assert_eq!(
        OValue::parse(&t.read(".config/yo/config.json")).unwrap(),
        OValue::parse(r#"{"repos": {}}"#).unwrap()
    );

    let again = t.plan(&copy());
    assert_eq!(
        said(&t, &again),
        [
            "keep .config/yo/claude-settings.json Installed",
            "keep .config/yo/statusline.sh Installed",
            "keep .claude/skills/yo-adopt Installed",
            "keep .claude/skills/yo-down Installed",
            "keep .claude/skills/yo-title Installed",
            "keep .config/yo/config.json Config",
        ]
    );
    assert!(!stale(&t.sys, &t.paths()));
}

#[test]
fn planning_changes_nothing() {
    let t = T::new();
    t.link(".local/bin/yo", "/src/yo/target/release/yo");
    t.workgroups(r#"[{"uniqueIdentifier": "builtin.claudeCode", "sessions": []}]"#);
    let opts = SetupOpts {
        merge_settings: true,
        runners: true,
        ..copy()
    };
    let p = t.plan(&opts);
    assert!(said(&t, &p).contains(&"workgroup Add".to_string()));
    let mut left: Vec<_> = walk(&t.home);
    left.sort();
    assert_eq!(
        left,
        [t.p(".local"), t.p(".local/bin"), t.p(".local/bin/yo")]
    );
    // Only questions: tool versions, iTerm's preferences, whether it runs.
    for c in t.sys.calls() {
        assert!(
            ["git", "jq", "gh", "osascript", "pgrep", "date"].contains(&c.program.as_str()),
            "{c:?}"
        );
        assert_ne!(c.program, "defaults");
    }
}

#[test]
fn off_macos_iterm_is_left_alone() {
    let t = T::new();
    t.workgroups(r#"[{"uniqueIdentifier": "builtin.claudeCode", "sessions": []}]"#);
    t.sys.set_os("linux");
    let opts = SetupOpts {
        runners: true,
        ..copy()
    };
    let p = t.plan(&opts);
    assert!(workgroup(&p.steps).is_none(), "{:?}", said(&t, &p));
    assert!(p.notes.is_empty(), "{:?}", p.notes);
    assert!(t.sys.calls().iter().all(|c| c.program != "osascript"));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        out.push(p.clone());
        if fs::symlink_metadata(&p).unwrap().is_dir() {
            out.extend(walk(&p));
        }
    }
    out
}

#[test]
fn an_older_copy_is_replaced_and_an_edited_one_backed_up_first() {
    let t = T::new();
    t.run(&copy());
    // An older yo's copy: on disk as the manifest recorded it.
    t.write(LAYER, "{\"old\": true}\n");
    let m = t.paths().setup_manifest();
    let text = fs::read_to_string(&m).unwrap();
    let mut man: Manifest = serde_json::from_str(&text).unwrap();
    let old = fnv(&[b"{\"old\": true}\n"]);
    man.files.insert(key(&t.p(LAYER)), old);
    fs::write(&m, serde_json::to_string(&man).unwrap()).unwrap();
    assert!(stale(&t.sys, &t.paths()));
    // An edited skill: not what yo wrote.
    t.write(&format!("{DOWN}/SKILL.md"), "mine");

    let p = t.run(&copy());
    let s = said(&t, &p);
    assert_eq!(s[0], "remove .config/yo/claude-settings.json copy");
    assert_eq!(s[1], "copy .config/yo/claude-settings.json");
    assert!(s.contains(&"backup .claude/skills/yo-down copy=false".to_string()));
    assert!(t.read(LAYER).contains("statusLine"));
    let bak = t.p(".claude/skills").read_dir().unwrap().find_map(|e| {
        let p = e.unwrap().path();
        p.to_string_lossy().contains("yo-down.bak-").then_some(p)
    });
    assert_eq!(
        fs::read_to_string(bak.unwrap().join("SKILL.md")).unwrap(),
        "mine"
    );
    assert!(!stale(&t.sys, &t.paths()));
}

#[test]
fn links_from_an_older_install_are_replaced_and_others_need_force() {
    let t = T::new();
    t.link(DOWN, "/src/yo/claude/skills/yo-down");
    t.link(LAYER, "/elsewhere/settings.json");
    let p = t.run(&copy());
    let s = said(&t, &p);
    assert!(s.contains(&format!("remove {DOWN} link")));
    assert!(s.contains(&format!("copy {DOWN}")));
    assert!(
        s.iter()
            .any(|l| l.starts_with(&format!("keep {LAYER} Foreign")))
    );
    assert!(fs::symlink_metadata(t.p(DOWN)).unwrap().is_dir());
    assert!(fs::symlink_metadata(t.p(LAYER)).unwrap().is_symlink());
    // Left alone, so it's no reason to say setup is out of date.
    assert!(!stale(&t.sys, &t.paths()));

    let p = t.run(&SetupOpts {
        force: true,
        ..copy()
    });
    let s = said(&t, &p);
    assert_eq!(s[0], format!("remove {LAYER} forced"));
    assert!(fs::symlink_metadata(t.p(LAYER)).unwrap().is_file());
}

#[test]
fn link_mode_links_into_the_checkout_and_names_it_in_the_config() {
    let t = T::new();
    let c = t.checkout("src/yo");
    let opts = SetupOpts {
        link: Some(c.clone()),
        ..copy()
    };
    let p = t.run(&opts);
    let s = said(&t, &p);
    assert_eq!(s[0], format!("link {LAYER} -> src/yo/claude/settings.json"));
    assert_eq!(s[3], format!("link {DOWN} -> src/yo/claude/skills/yo-down"));
    assert_eq!(
        fs::read_link(t.p(DOWN)).unwrap(),
        c.join("claude/skills/yo-down")
    );
    let cfg = OValue::parse(&t.read(".config/yo/config.json")).unwrap();
    let path = cfg
        .get("repos")
        .and_then(|r| r.get("yo"))
        .and_then(|y| y.get("path"));
    assert_eq!(
        path,
        Some(&OValue::String(c.to_string_lossy().into_owned()))
    );
    assert!(
        said(&t, &t.plan(&opts))
            .iter()
            .all(|l| l.starts_with("keep"))
    );

    // Back to copies: the links are yo's, so they're replaced.
    let p = t.run(&copy());
    assert_eq!(said(&t, &p)[0], format!("remove {LAYER} link"));
    assert!(fs::symlink_metadata(t.p(LAYER)).unwrap().is_file());
}

#[test]
fn link_mode_needs_a_yo_checkout() {
    let t = T::new();
    t.write("src/other/README", "x");
    let err = plan(
        &t.sys,
        &t.paths(),
        &SetupOpts {
            link: Some(t.p("src/other")),
            ..copy()
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("isn't a yo checkout"), "{err}");
    assert!(
        plan(
            &t.sys,
            &t.paths(),
            &SetupOpts {
                link: Some(t.p("nowhere")),
                ..copy()
            }
        )
        .is_err()
    );
}

#[test]
fn uninstall_takes_out_only_what_yo_put_in() {
    let t = T::new();
    t.run(&copy());
    t.write(&format!("{DOWN}/SKILL.md"), "mine");
    fs::remove_dir_all(t.p(".claude/skills/yo-title")).unwrap();
    t.link(".claude/skills/yo-title", "/src/yo/claude/skills/yo-title");
    let opts = SetupOpts {
        uninstall: true,
        ..copy()
    };
    let p = t.run(&opts);
    assert_eq!(
        said(&t, &p),
        [
            "remove .config/yo/claude-settings.json copy",
            "remove .config/yo/statusline.sh copy",
            "remove .claude/skills/yo-adopt copy",
            "keep .claude/skills/yo-down Edited",
            "remove .claude/skills/yo-title link",
            "keep .config/yo/config.json Config",
            "manifest false",
        ]
    );
    assert!(!t.p(LAYER).exists());
    assert!(t.p(DOWN).exists());
    assert!(t.p(".config/yo/config.json").exists());
    assert!(!t.paths().setup_manifest().exists());
    assert!(!stale(&t.sys, &t.paths()));
}

#[test]
fn a_dangling_config_link_is_replaced() {
    let t = T::new();
    t.link(".config/yo/config.json", "/gone/config.json");
    let s = said(&t, &t.run(&copy()));
    assert!(s.contains(&"remove .config/yo/config.json dangling".to_string()));
    assert!(
        fs::symlink_metadata(t.p(".config/yo/config.json"))
            .unwrap()
            .is_file()
    );
}

#[test]
fn merge_settings_keeps_the_rest_and_takes_only_its_keys_back() {
    let t = T::new();
    let settings = ".claude/settings.json";
    t.write(
        settings,
        r#"{"model": "opus", "statusLine": {"type": "x", "keep": 1}}"#,
    );
    let merge = SetupOpts {
        merge_settings: true,
        ..copy()
    };
    let s = said(&t, &t.run(&merge));
    assert!(s.contains(&format!("backup {settings} copy=true")));
    assert!(s.contains(&format!("write {settings} merged")));
    let v = OValue::parse(&t.read(settings)).unwrap();
    assert_eq!(v.get("model"), Some(&OValue::String("opus".into())));
    let sl = v.get("statusLine").unwrap();
    assert_eq!(sl.get("type"), Some(&OValue::String("command".into())));
    assert!(sl.get("keep").is_some(), "objects merge key by key");
    assert!(said(&t, &t.plan(&merge)).contains(&format!("keep {settings} Merged")));

    let s = said(
        &t,
        &t.run(&SetupOpts {
            uninstall: true,
            ..merge.clone()
        }),
    );
    assert!(s.contains(&format!("write {settings} unmerged")));
    let v = OValue::parse(&t.read(settings)).unwrap();
    assert!(v.get("statusLine").is_none());
    assert!(v.get("model").is_some());

    t.write(settings, "not json");
    assert!(plan(&t.sys, &t.paths(), &merge).is_err());
}

#[test]
fn merge_settings_creates_the_file_when_there_is_none() {
    let t = T::new();
    let s = said(
        &t,
        &t.run(&SetupOpts {
            merge_settings: true,
            ..copy()
        }),
    );
    assert!(s.contains(&"write .claude/settings.json settings".to_string()));
    assert!(t.read(".claude/settings.json").contains("statusLine"));
}

/// yo's workgroup: added beside the others (the workgroups saved first),
/// left alone once it's there, and taken out by uninstalling.
#[test]
fn the_yo_workgroup_is_added_once_and_taken_out() {
    let t = T::new();
    t.sys.push_ids(["abcd-1234"]);
    let old = r#"[{"uniqueIdentifier":"other"},{"uniqueIdentifier":"builtin.claudeCode","sessions":[{"kind":{"kind":"root"}}]}]"#;
    t.workgroups(old);
    t.sys.answer("pgrep", &["-axq", "iTerm2"], ok(""));
    let iterm = SetupOpts {
        runners: true,
        ..copy()
    };
    let p = t.plan(&iterm);
    let Some(iterm::SetupStep::Workgroup {
        change: iterm::GroupChange::Add,
        new,
        backup,
        running,
        ..
    }) = workgroup(&p.steps)
    else {
        panic!("{:?}", p.steps)
    };
    assert!(running);
    let groups = OValue::parse(new).unwrap();
    let OValue::Array(gs) = &groups else { panic!() };
    // The others as they were, yo's after them.
    assert_eq!(gs[..2], OValue::parse(old).unwrap().as_array().unwrap()[..]);
    assert_eq!(
        gs[2].get("uniqueIdentifier"),
        Some(&OValue::String("yo".into()))
    );
    let members = gs[2].get("sessions").and_then(OValue::as_array).unwrap();
    let field = |i: usize, k: &str| members[i].get(k).cloned();
    let kind = |i: usize| members[i].get("kind").and_then(|k| k.get("kind")).cloned();
    assert_eq!(kind(0), Some(OValue::String("root".into())));
    assert_eq!(kind(1), Some(OValue::String("peer".into())));
    assert_eq!(field(1, "displayName"), Some(OValue::String("CLI".into())));
    assert_eq!(
        field(1, "uniqueIdentifier"),
        Some(OValue::String("ABCD-1234".into()))
    );
    assert_eq!(field(1, "parentID"), field(0, "uniqueIdentifier"));
    // The shell has yo's profile for it, the session iTerm's choice.
    assert_eq!(
        field(1, "profileGUID"),
        Some(OValue::String("yo-shell-dynamic-profile".into()))
    );
    assert_eq!(field(0, "profileGUID"), None);

    let hex = |s: &str| -> String { s.bytes().map(|b| format!("{b:02x}")).collect() };
    let args = |h: &str| -> Vec<String> {
        ["write", "com.googlecode.iterm2", "Workgroups", "-data", h]
            .map(str::to_string)
            .to_vec()
    };
    let added = args(&hex(new));
    let added_strs: Vec<&str> = added.iter().map(String::as_str).collect();
    t.sys.answer("defaults", &added_strs, ok(""));
    execute(&t.sys, &p, &mut |_| {}).unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), old);
    assert!(
        t.sys
            .calls()
            .iter()
            .any(|c| c.program == "defaults" && c.args == added)
    );

    t.workgroups(&groups.to_compact());
    assert!(said(&t, &t.plan(&iterm)).contains(&"workgroup-present".to_string()));

    // Uninstalling takes out yo's, and only yo's.
    let un = t.plan(&SetupOpts {
        uninstall: true,
        ..iterm
    });
    let Some(iterm::SetupStep::Workgroup {
        change: iterm::GroupChange::Remove,
        new,
        ..
    }) = workgroup(&un.steps)
    else {
        panic!("{:?}", un.steps)
    };
    assert_eq!(OValue::parse(new).unwrap(), OValue::parse(old).unwrap());
}

/// A workgroup added before its shell had a profile gets it. Only a shell
/// with none: a profile someone chose, and peers that aren't shells, stay.
#[test]
fn an_older_yo_workgroup_s_shell_gets_the_profile() {
    let t = T::new();
    let peer = |name: &str, rest: &str| {
        format!(r#"{{"displayName":"{name}","kind":{{"kind":"peer"}}{rest}}}"#)
    };
    let groups = |members: &[String]| {
        format!(
            r#"[{{"uniqueIdentifier":"yo","sessions":[{{"kind":{{"kind":"root"}}}},{}]}}]"#,
            members.join(",")
        )
    };
    let theirs = [
        peer("Chosen", r#","profileGUID":"mine""#),
        peer("Runs", r#","command":"top""#),
        peer(
            "Web",
            r#","mode":"browser","urlString":"https://example.com""#,
        ),
    ];
    let shell = r#","mode":"regular","command":"","urlString":"""#;
    let mut members = vec![peer("CLI", shell)];
    members.extend(theirs.clone());
    t.workgroups(&groups(&members));
    let iterm = SetupOpts {
        runners: true,
        ..copy()
    };
    let p = t.plan(&iterm);
    let Some(iterm::SetupStep::Workgroup {
        change: iterm::GroupChange::Update,
        new,
        ..
    }) = workgroup(&p.steps)
    else {
        panic!("{:?}", p.steps)
    };
    members[0] = peer(
        "CLI",
        &format!(r#"{shell},"profileGUID":"yo-shell-dynamic-profile""#),
    );
    assert_eq!(
        OValue::parse(new).unwrap(),
        OValue::parse(&groups(&members)).unwrap()
    );

    // Once given, and with only the others, there's nothing to change.
    for done in [members, theirs.to_vec()] {
        t.workgroups(&groups(&done));
        assert!(said(&t, &t.plan(&iterm)).contains(&"workgroup-present".to_string()));
    }
}

#[test]
fn an_iterm_with_no_workgroups_yet_gets_yo_s() {
    let t = T::new();
    let v = serde_json::json!({ "peer": false, "noWorkgroups": true, "default": { "Name": "Default" } });
    t.sys
        .answer_ok("osascript", &["-l", "JavaScript", "-"], &v.to_string());
    let p = t.plan(&SetupOpts {
        runners: true,
        ..copy()
    });
    let Some(iterm::SetupStep::Workgroup {
        change: iterm::GroupChange::Add,
        old,
        new,
        ..
    }) = workgroup(&p.steps)
    else {
        panic!("{:?}", p.steps)
    };
    assert_eq!(old, "[]");
    assert_eq!(OValue::parse(new).unwrap().as_array().unwrap().len(), 1);
}

#[test]
fn unreadable_workgroups_are_a_warning_not_a_failure() {
    // Not the list expected; or there, but not readable as text (so not
    // "none yet", which would write yo's over them).
    for prefs in [
        serde_json::json!({ "peer": false, "workgroups": r#"{"not": "a list"}"# }),
        serde_json::json!({ "peer": false, "default": { "Name": "Default" } }),
    ] {
        let t = T::new();
        t.sys
            .answer_ok("osascript", &["-l", "JavaScript", "-"], &prefs.to_string());
        let p = t.plan(&SetupOpts {
            runners: true,
            ..copy()
        });
        assert!(
            matches!(&p.notes[..], [Note::Warn(w)] if w.contains("workgroups")),
            "{prefs}"
        );
        assert!(
            !said(&t, &p).iter().any(|s| s.contains("workgroup")),
            "{prefs}"
        );
    }
}

#[test]
fn missing_tools_are_warned_about() {
    let t = T::new();
    t.sys.answer("jq", &["--version"], crate::fake::failed(127));
    let p = t.plan(&copy());
    assert!(matches!(&p.notes[..], [Note::Warn(w)] if w.starts_with("jq not found")));
}

#[test]
fn an_old_link_to_a_checkouts_yo_goes_unless_it_is_running() {
    let t = T::new();
    t.link(".local/bin/yo", "/src/yo/target/release/yo");
    let s = said(&t, &t.run(&copy()));
    assert!(s.contains(&"remove .local/bin/yo old-yo".to_string()));
    assert!(fs::symlink_metadata(t.p(".local/bin/yo")).is_err());

    // Someone else's yo there is left alone.
    t.link(".local/bin/yo", "/opt/other/yo");
    assert!(
        !said(&t, &t.plan(&copy()))
            .iter()
            .any(|l| l.contains(".local/bin"))
    );
}

#[test]
fn stale_needs_a_manifest_and_ignores_links() {
    let t = T::new();
    assert!(!stale(&t.sys, &t.paths()));
    let c = t.checkout("src/yo");
    t.run(&SetupOpts {
        link: Some(c),
        ..copy()
    });
    assert!(!stale(&t.sys, &t.paths()));
    // A file this yo has that the last run didn't install.
    let m = t.paths().setup_manifest();
    let mut man: Manifest = serde_json::from_str(&fs::read_to_string(&m).unwrap()).unwrap();
    man.files.remove(&key(&t.p(DOWN)));
    fs::write(&m, serde_json::to_string(&man).unwrap()).unwrap();
    assert!(stale(&t.sys, &t.paths()));
}

/// Codex's skills go in its home, only once it has one (setup is stale
/// when it appears), linked like Claude's, and come out on uninstall.
#[test]
fn codex_skills_go_in_codex_home_once_there_is_one() {
    let t = T::new();
    t.run(&copy());
    assert!(!t.p(".codex").exists(), "no Codex, no ~/.codex");
    assert!(!stale(&t.sys, &t.paths()));

    fs::create_dir(t.p(".codex")).unwrap();
    assert!(stale(&t.sys, &t.paths()), "a new Codex wants setup run");
    let p = t.run(&copy());
    let s = said(&t, &p);
    for skill in ["yo-adopt", "yo-down", "yo-title"] {
        assert!(s.contains(&format!("copy .codex/skills/{skill}")), "{s:?}");
    }
    let down = t.read(".codex/skills/yo-down/SKILL.md");
    assert!(down.contains("name: yo-down") && down.contains("$yo-down"));
    assert!(!down.contains("claude"), "written for Codex");
    assert!(!stale(&t.sys, &t.paths()));

    // CODEX_HOME moves them.
    t.sys
        .set_env("CODEX_HOME", &t.p("elsewhere").to_string_lossy());
    fs::create_dir(t.p("elsewhere")).unwrap();
    assert!(said(&t, &t.plan(&copy())).contains(&"copy elsewhere/skills/yo-title".to_string()));
    t.sys.set_env("CODEX_HOME", "");

    let c = t.checkout("src/yo");
    let s = said(
        &t,
        &t.run(&SetupOpts {
            link: Some(c.clone()),
            ..copy()
        }),
    );
    assert!(
        s.contains(&"link .codex/skills/yo-down -> src/yo/codex/skills/yo-down".to_string()),
        "{s:?}"
    );

    let s = said(
        &t,
        &t.run(&SetupOpts {
            uninstall: true,
            ..copy()
        }),
    );
    assert!(
        s.contains(&"remove .codex/skills/yo-adopt link".to_string()),
        "{s:?}"
    );
    assert!(!t.p(".codex/skills/yo-adopt").exists());
    assert!(t.p(".codex").is_dir(), "Codex's home stays");
}

const HOOKS: &str = ".codex/hooks.json";

/// yo's hook in `~/.codex/hooks.json` is added only when asked, kept
/// current, needs approving until Codex has, and comes out on uninstall
/// with the person's own hooks kept.
#[test]
fn codex_hook_only_when_asked() {
    let t = T::new();
    t.sys
        .answer_ok("codex", &["--version"], "codex-cli 0.172.0");
    assert_eq!(
        hook_offers(&t.sys)
            .iter()
            .map(|o| o.harness.as_str())
            .collect::<Vec<_>>(),
        ["codex"]
    );
    let p = t.run(&copy());
    assert!(
        !said(&t, &p).iter().any(|s| s.contains(HOOKS)),
        "not asked: not added"
    );
    assert!(!t.p(HOOKS).exists());

    let theirs = r#"{"hooks":{"SessionEnd":[{"hooks":[{"type":"command","command":"mine"}]}]}}"#;
    t.write(HOOKS, theirs);
    let hooked = SetupOpts {
        hooks: true,
        ..copy()
    };
    let p = t.run(&hooked);
    let s = said(&t, &p);
    assert!(s.contains(&format!("backup {HOOKS} copy=true")), "{s:?}");
    assert!(s.contains(&format!("write {HOOKS} hook")), "{s:?}");
    assert_eq!(p.approve.len(), 1);
    assert_eq!(p.approve[0].command, "codex");
    // Said before Codex opens: what to choose, and how to get back.
    for want in ["Trust all", "/quit to come back to setup"] {
        assert!(p.approve[0].how.contains(want), "{}", p.approve[0].how);
    }
    let cmd = format!("'{}' _session-hook codex", t.sys.exe().display());
    let v = OValue::parse(&t.read(HOOKS)).unwrap();
    let groups = v.get("hooks").and_then(|h| h.get("SessionEnd")).unwrap();
    assert_eq!(
        groups.to_compact(),
        format!(
            r#"[{{"hooks":[{{"type":"command","command":"mine"}}]}},{{"hooks":[{{"type":"command","command":{}}}]}}]"#,
            serde_json::to_string(&cmd).unwrap()
        )
    );
    assert!(hook_offers(&t.sys).is_empty(), "in place: nothing to offer");
    assert!(!hook_approved(&t.sys, "codex"));

    // Approved only where yo's first hook is: still not approved.
    let approve = |keys: &[&str]| {
        let tables: String = keys
            .iter()
            .map(|k| {
                format!(
                    "[hooks.state.\"{}:{k}\"]\ntrusted_hash = \"sha256:x\"\n",
                    t.p(HOOKS).display()
                )
            })
            .collect();
        t.write(".codex/config.toml", &tables);
    };
    approve(&["session_end:1:0"]);
    assert!(!hook_approved(&t.sys, "codex"));
    // Once Codex has approved both (under their places in the file), a run
    // without --hooks keeps them and asks nothing.
    approve(&["session_end:1:0", "permission_request:0:0"]);
    assert!(hook_approved(&t.sys, "codex"));
    let p = t.run(&copy());
    assert!(said(&t, &p).contains(&format!("keep {HOOKS} Hooked")));
    assert!(p.approve.is_empty());

    let p = t.run(&SetupOpts {
        uninstall: true,
        ..copy()
    });
    assert!(said(&t, &p).contains(&format!("write {HOOKS} unhook")));
    assert_eq!(
        OValue::parse(&t.read(HOOKS)).unwrap(),
        OValue::parse(theirs).unwrap()
    );
}

#[test]
fn codex_hook_isnt_offered_without_codex() {
    let t = T::new();
    t.sys
        .answer("codex", &["--version"], crate::fake::failed(127));
    assert!(hook_offers(&t.sys).is_empty());
}

#[test]
fn a_misshapen_codex_hooks_file_is_warned_about_and_left_alone() {
    let t = T::new();
    t.write(HOOKS, r#"{"hooks":[]}"#);
    let p = t.plan(&SetupOpts {
        hooks: true,
        ..copy()
    });
    assert!(p.notes.iter().any(|n| matches!(n,
        Note::Warn(s) if s.ends_with("isn't shaped like a hooks file, so yo's hook wasn't added; fix or move it first"))));
    assert!(
        !said(&t, &p).iter().any(|s| s.contains(HOOKS)),
        "{:?}",
        said(&t, &p)
    );
    assert!(p.approve.is_empty());
}

const CLAUDE_JSON: &str = ".claude.json";
const CODEX_TOML: &str = ".codex/config.toml";

/// `yo mcp` goes into each installed harness's config only when asked,
/// is kept current once there, and comes out on uninstall, the rest of
/// each file kept.
#[test]
fn yo_mcp_only_when_asked_and_only_for_installed_harnesses() {
    let t = T::new();
    t.sys.answer_ok("claude", &["--version"], "2.1.335");
    t.sys
        .answer("codex", &["--version"], crate::fake::failed(127));
    let claude = r#"{"numStartups":3,"mcpServers":{"mine":{"command":"x"}}}"#;
    t.write(CLAUDE_JSON, claude);
    let offered: Vec<String> = mcp_offers(&t.sys).into_iter().map(|o| o.harness).collect();
    assert_eq!(offered, ["claude"]);
    let p = t.run(&copy());
    let s = said(&t, &p);
    assert!(
        !s.iter().any(|s| s.contains(CLAUDE_JSON)),
        "not asked: {s:?}"
    );

    let asked = SetupOpts {
        mcp: true,
        ..copy()
    };
    let p = t.run(&asked);
    let s = said(&t, &p);
    assert!(
        s.contains(&format!("backup {CLAUDE_JSON} copy=true")),
        "{s:?}"
    );
    assert!(s.contains(&format!("write {CLAUDE_JSON} mcp")), "{s:?}");
    // Codex isn't installed: its config isn't made.
    assert!(!t.p(CODEX_TOML).exists(), "{s:?}");
    let exe = t.sys.exe().display().to_string();
    let v = OValue::parse(&t.read(CLAUDE_JSON)).unwrap();
    assert_eq!(
        v.get("mcpServers").unwrap().to_compact(),
        format!(
            r#"{{"mine":{{"command":"x"}},"yo":{{"type":"stdio","command":{},"args":["mcp"],"env":{{}}}}}}"#,
            serde_json::to_string(&exe).unwrap()
        )
    );
    assert!(mcp_offers(&t.sys).is_empty(), "in place: nothing to offer");

    // An older yo's Claude server: kept current without asking.
    let older =
        r#"{"mcpServers":{"yo":{"type":"stdio","command":"/old/yo","args":["mcp"],"env":{}}}}"#;
    t.write(CLAUDE_JSON, older);
    let p = t.run(&copy());
    let s = said(&t, &p);
    assert!(s.contains(&format!("write {CLAUDE_JSON} mcp")), "{s:?}");
    let v = OValue::parse(&t.read(CLAUDE_JSON)).unwrap();
    let yo = v.get("mcpServers").and_then(|m| m.get("yo")).unwrap();
    assert_eq!(yo.get("command"), Some(&OValue::String(exe.clone())));
    t.write(CLAUDE_JSON, claude);
    t.run(&asked);

    // Codex installed since, with its server there from an older yo: kept
    // current without asking, as Claude's is.
    t.sys
        .answer_ok("codex", &["--version"], "codex-cli 0.172.0");
    let toml = "model = \"x\"\n\n[mcp_servers.yo]\ncommand = \"/old/yo\"\nargs = [\"mcp\"]\n";
    t.write(CODEX_TOML, toml);
    let p = t.run(&copy());
    let s = said(&t, &p);
    assert!(s.contains(&format!("keep {CLAUDE_JSON} Served")), "{s:?}");
    assert!(s.contains(&format!("write {CODEX_TOML} mcp")), "{s:?}");
    assert_eq!(
        t.read(CODEX_TOML),
        format!(
            "model = \"x\"\n\n[mcp_servers.yo]\ncommand = {}\nargs = [\"mcp\"]\n",
            serde_json::to_string(&exe).unwrap()
        )
    );

    let p = t.run(&SetupOpts {
        uninstall: true,
        ..copy()
    });
    let s = said(&t, &p);
    assert!(s.contains(&format!("write {CLAUDE_JSON} unmcp")), "{s:?}");
    assert!(s.contains(&format!("write {CODEX_TOML} unmcp")), "{s:?}");
    assert_eq!(
        OValue::parse(&t.read(CLAUDE_JSON)).unwrap(),
        OValue::parse(claude).unwrap()
    );
    assert_eq!(t.read(CODEX_TOML), "model = \"x\"\n");
}

#[test]
fn someone_elses_server_named_yo_is_warned_about_and_left_alone() {
    let t = T::new();
    t.sys.answer_ok("claude", &["--version"], "2.1.335");
    let claude = r#"{"mcpServers":{"yo":{"command":"theirs","args":["serve"]}}}"#;
    t.write(CLAUDE_JSON, claude);
    assert!(mcp_offers(&t.sys).is_empty());
    let p = t.run(&SetupOpts {
        mcp: true,
        ..copy()
    });
    assert!(p.notes.iter().any(|n| matches!(n,
        Note::Warn(s) if s.contains("has an MCP server named yo that isn't yo's"))));
    let p = t.run(&SetupOpts {
        uninstall: true,
        ..copy()
    });
    assert!(!said(&t, &p).iter().any(|s| s.contains(CLAUDE_JSON)));
    assert_eq!(t.read(CLAUDE_JSON), claude);
}
