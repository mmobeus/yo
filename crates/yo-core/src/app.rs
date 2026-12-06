//! `yo app`: opening the menu bar app, `yo.app`, from beside this `yo`.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::sys::{CommandSpec, Sys};

/// Where the app listens while it runs, as `yo app` tells it: yo's own
/// [`Paths::app_socket`], so the app (which links no yo-core) needn't know
/// the rule for yo's state directory. Without it the app doesn't listen,
/// and yo's hook goes on notifying.
pub const APP_SOCKET: &str = "YO_APP_SOCKET";

/// What `yo app` passes on to the app, which starts its own `yo _api`
/// with them: the settings yo reads, and where its programs are. An app
/// `open` starts gets launchd's environment, not the shell's, so without
/// these it would read another config or state directory, and not find
/// `gh` or `claude`. Not a session's identity (`CLAUDE_CODE_SESSION_ID`,
/// `ITERM_SESSION_ID`, `TMUX`, ...): `yo app` run inside a session mustn't
/// make the app look like that session.
const PASSED: &[&str] = &[
    "HOME",
    "PATH",
    "SHELL",
    "EDITOR",
    "VISUAL",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "CODEX_HOME",
    "YO_CONFIG",
    "YO_BRANCH_PREFIX",
    "YO_CLAUDE_CMD",
    "YO_CLONE_ROOT",
    "YO_DEFAULT_REPO",
    "YO_DRY_LAUNCH",
    "YO_HARNESS",
    "YO_LAYOUT",
    "YO_MEMORIES",
    "YO_MODE",
    "YO_NOTIFY",
    "YO_RUNNER",
];

/// The app's bundle: `yo.app` beside the `yo` at `exe`, once symlinks
/// are followed. Homebrew runs `yo` as `bin/yo`, a link into its Cellar,
/// and links only files from the formula's `bin`, so the bundle the formula
/// installs is beside the Cellar's `yo`, not the link (and macOS's
/// `current_exe` doesn't follow the link).
pub fn bundle(exe: &Path) -> PathBuf {
    std::fs::canonicalize(exe)
        .unwrap_or_else(|_| exe.to_path_buf())
        .with_file_name("yo.app")
}

/// Opens the app beside the `yo` at `exe` (`open`, with the environment
/// it passes on), and says where it was. Opened while it runs, the app
/// shows its window, and the environment it started with stays.
pub fn open(sys: &dyn Sys, exe: &Path) -> Result<PathBuf> {
    let cmd = command(sys, exe)?;
    let ran = sys
        .cmd()
        .run(&cmd)
        .map_err(|e| Error::Failed(format!("open: {e}")))?;
    let bundle = bundle(exe);
    if !ran.success() {
        return Err(Error::Failed(format!(
            "open couldn't open {}: {}",
            bundle.display(),
            String::from_utf8_lossy(&ran.stderr).trim()
        )));
    }
    Ok(bundle)
}

/// How [`open`] opens it.
fn command(sys: &dyn Sys, exe: &Path) -> Result<CommandSpec> {
    if sys.os() != "macos" {
        return Err(Error::Refused("yo app runs on macOS only, for now".into()));
    }
    let bundle = bundle(exe);
    if !bundle.join("Contents/MacOS/yo-app").is_file() {
        return Err(Error::Refused(format!(
            "no app at {}: Homebrew's yo installs one (`brew upgrade yo`), and `cargo xtask app` in a checkout of yo builds one beside its target/debug/yo",
            bundle.display()
        )));
    }
    let mut cmd = CommandSpec::new("open");
    for key in PASSED {
        if let Some(value) = sys.env(key) {
            cmd.args.push("--env".into());
            cmd.args.push(format!("{key}={value}"));
        }
    }
    cmd.args.push("--env".into());
    cmd.args.push(format!(
        "{APP_SOCKET}={}",
        Paths::new(sys).app_socket().display()
    ));
    cmd.args.push(bundle.to_string_lossy().into_owned());
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::fake::{FakeSys, TempDir};

    fn built(t: &TempDir) -> PathBuf {
        built_in(t.path())
    }

    /// `dir/bin/yo` (not written), with `dir/bin/yo.app` beside it.
    fn built_in(dir: &Path) -> PathBuf {
        let exe = dir.join("bin/yo");
        fs::create_dir_all(dir.join("bin/yo.app/Contents/MacOS")).unwrap();
        fs::write(dir.join("bin/yo.app/Contents/MacOS/yo-app"), "").unwrap();
        exe
    }

    #[test]
    fn it_opens_the_bundle_beside_yo_with_yos_settings_and_not_a_sessions_identity() {
        let t = TempDir::new().unwrap();
        let exe = built(&t);
        let sys = FakeSys::new(t.path());
        sys.set_env("PATH", "/opt/homebrew/bin:/usr/bin");
        sys.set_env("YO_CONFIG", "/tmp/c.json");
        sys.set_env("XDG_STATE_HOME", "/tmp/s");
        sys.set_env("CLAUDE_CODE_SESSION_ID", "s-1");
        sys.set_env("ITERM_SESSION_ID", "w0t0p0:x");
        sys.set_env("TMUX", "/tmp/tmux-1/default,1,0");
        let cmd = command(&sys, &exe).unwrap();
        assert_eq!(cmd.program, "open");
        let bundle = t.path().join("bin/yo.app").display().to_string();
        let passed: Vec<&str> = cmd
            .args
            .iter()
            .skip(1)
            .step_by(2)
            .map(String::as_str)
            .collect();
        assert!(
            passed.contains(&"PATH=/opt/homebrew/bin:/usr/bin"),
            "{cmd:?}"
        );
        assert!(passed.contains(&"YO_CONFIG=/tmp/c.json"), "{cmd:?}");
        assert!(passed.contains(&"XDG_STATE_HOME=/tmp/s"), "{cmd:?}");
        // Where to listen, by yo's own rule for its state directory.
        assert!(
            passed.contains(&"YO_APP_SOCKET=/tmp/s/yo/app/app.sock"),
            "{cmd:?}"
        );
        assert!(
            !cmd.args.iter().any(|a| a.starts_with("CLAUDE_CODE")
                || a.starts_with("ITERM")
                || a.starts_with("TMUX")),
            "{cmd:?}"
        );
        assert_eq!(cmd.args.last(), Some(&bundle));
    }

    #[cfg(unix)]
    #[test]
    fn it_follows_a_link_to_yo_to_the_bundle_beside_the_real_one() {
        // Homebrew's layout: bin/yo links to the Cellar's, and the bundle
        // is only in the Cellar.
        let t = TempDir::new().unwrap();
        let cellar = t.path().join("Cellar/yo/1.0");
        let real = built_in(&cellar);
        fs::write(&real, "").unwrap();
        fs::create_dir_all(t.path().join("bin")).unwrap();
        let link = t.path().join("bin/yo");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let sys = FakeSys::new(t.path());
        let cmd = command(&sys, &link).unwrap();
        let bundle = cellar.join("bin/yo.app");
        assert_eq!(cmd.args.last(), Some(&bundle.display().to_string()));
    }

    #[test]
    fn with_no_bundle_beside_it_says_how_to_build_one() {
        let t = TempDir::new().unwrap();
        let sys = FakeSys::new(t.path());
        let exe = t.path().join("bin/yo");
        let err = command(&sys, &exe).unwrap_err().to_string();
        assert!(err.starts_with("no app at "), "{err}");
        assert!(err.contains("cargo xtask app"), "{err}");
    }

    #[test]
    fn it_runs_open_and_says_where_or_why_open_failed() {
        let t = TempDir::new().unwrap();
        let exe = built(&t);
        let sys = FakeSys::new(t.path());
        let cmd = command(&sys, &exe).unwrap();
        let args: Vec<&str> = cmd.args.iter().map(String::as_str).collect();
        // Unanswered, the fake's `open` fails.
        let err = open(&sys, &exe).unwrap_err().to_string();
        let bundle = t.path().join("bin/yo.app");
        assert!(
            err.starts_with(&format!("open couldn't open {}: ", bundle.display())),
            "{err}"
        );
        sys.answer_ok("open", &args, "");
        assert_eq!(open(&sys, &exe).unwrap(), bundle);
        assert_eq!(sys.calls().last(), Some(&cmd));
    }

    #[test]
    fn it_runs_on_macos_only() {
        let t = TempDir::new().unwrap();
        let exe = built(&t);
        let sys = FakeSys::new(t.path());
        sys.set_os("linux");
        let err = command(&sys, &exe).unwrap_err().to_string();
        assert_eq!(err, "yo app runs on macOS only, for now");
    }
}
