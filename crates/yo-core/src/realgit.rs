//! Tests against real git: the fake `Sys` with real commands, so git
//! itself says what's dirty and what it refuses to remove. Test-only.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::fake::FakeSys;
use crate::plan::{Action, Note, Report};
use crate::runner::{LaunchSpec, Launched};
use crate::sys::{CommandRunner, CommandSpec, ProcessTable, RealSys, Sys};

pub(crate) static REAL: RealSys = RealSys;

/// The fake, with real commands.
pub(crate) struct GitSys(pub(crate) FakeSys);

impl Sys for GitSys {
    fn now(&self) -> SystemTime {
        self.0.now()
    }
    fn new_session_id(&self) -> String {
        self.0.new_session_id()
    }
    fn pick(&self, n: usize) -> usize {
        self.0.pick(n)
    }
    fn env(&self, key: &str) -> Option<String> {
        self.0.env(key)
    }
    fn env_names(&self) -> Vec<String> {
        self.0.env_names()
    }
    fn home(&self) -> PathBuf {
        self.0.home()
    }
    fn cmd(&self) -> &dyn CommandRunner {
        &REAL
    }
    fn procs(&self) -> &dyn ProcessTable {
        self.0.procs()
    }
    fn hostname(&self) -> String {
        self.0.hostname()
    }
    fn exe(&self) -> PathBuf {
        self.0.exe()
    }
    fn pid(&self) -> u32 {
        self.0.pid()
    }
    fn sleep(&self, d: Duration) {
        self.0.sleep(d);
    }
}

/// `git -C dir args...`, for real, with a fixed identity; panics if it fails.
pub(crate) fn run(dir: &Path, args: &[&str]) -> String {
    let spec = CommandSpec::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "init.defaultBranch=main",
        ])
        .arg("-C")
        .arg(dir.to_string_lossy())
        .args(args.iter().copied());
    let out = REAL.run(&spec).unwrap();
    assert!(
        out.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.text()
}

#[derive(Default)]
pub(crate) struct Said(pub(crate) Vec<String>);
impl Report for Said {
    fn note(&mut self, n: &Note) {
        let (Note::Info(s) | Note::Detail(s) | Note::Warn(s)) = n;
        self.0.push(s.clone());
    }
    fn doing(&mut self, _: &Action) {}
    fn launched(&mut self, _: &LaunchSpec, _: &Launched) {}
}

/// `git -c protocol.file.allow=always -C dir args...`: git refuses a
/// submodule from a local path otherwise.
pub(crate) fn run_sub(dir: &Path, args: &[&str]) -> String {
    let mut all = vec!["-c", "protocol.file.allow=always"];
    all.extend_from_slice(args);
    run(dir, &all)
}

/// A repo with one commit, on its own bare origin under `home`, added to
/// `clone` as submodule `sub`, committed and pushed to `clone`'s origin's
/// `main`.
pub(crate) fn add_submodule(home: &Path, clone: &Path) {
    let origin = home.join("sub.git");
    let src = home.join("sub-src");
    std::fs::create_dir_all(&src).unwrap();
    run(home, &["init", "-q", "--bare", &origin.to_string_lossy()]);
    run(&src, &["init", "-q"]);
    run(&src, &["commit", "-q", "--allow-empty", "-m", "s"]);
    run(
        &src,
        &["push", "-q", &origin.to_string_lossy(), "HEAD:main"],
    );
    run_sub(
        clone,
        &["submodule", "add", "-q", &origin.to_string_lossy(), "sub"],
    );
    run(clone, &["commit", "-q", "-m", "sub"]);
    run(clone, &["push", "-q", "origin", "HEAD:main"]);
    run(clone, &["fetch", "-q", "origin"]);
}
