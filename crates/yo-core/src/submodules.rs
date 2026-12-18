//! A worktree's submodules, and what removing the worktree would lose in
//! them. git won't remove a worktree with submodules without `--force`,
//! clean or not, and a forced removal deletes each submodule's repository
//! with it: a linked worktree keeps them under its own git dir
//! (`.git/worktrees/<name>/modules/`). So before forcing, yo checks each
//! one itself, at any depth: uncommitted changes, and commits that are on
//! no remote. It doesn't trust the worktree's own `git status` for this:
//! `.gitmodules` (`ignore = dirty`) or config can hide a dirty submodule
//! from it.

use std::fs;
use std::path::Path;

use crate::git;
use crate::sys::Sys;

/// A worktree's submodules, as removing it would find them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Submodules {
    /// Whether it has any, checked out or only in its git dir: then git
    /// removes it only with `--force`.
    pub any: bool,
    /// What removing it would lose, a line each, starting with the
    /// submodule's path: an uncommitted change (as `git status
    /// --porcelain` gives it), commits on no remote, or what yo couldn't
    /// read (counted as lost).
    pub work: Vec<String>,
}

/// The submodules of worktree `top`. Reads only.
pub fn check(sys: &dyn Sys, top: &Path) -> Submodules {
    let mut s = Submodules::default();
    checked_out(sys, top, "", &mut s);
    if let Some(gd) = git::git(sys, top, &["rev-parse", "--absolute-git-dir"]) {
        let modules = Path::new(&gd).join("modules");
        if modules.is_dir() {
            s.any = true;
            repos(sys, &modules, "", &mut s);
        }
    }
    s
}

/// `name` under `parent` (`""` at the top).
fn under(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// The submodules checked out under `dir` (submodule `parent`, `""` at the
/// top), and theirs: each one's uncommitted changes.
fn checked_out(sys: &dyn Sys, dir: &Path, parent: &str, s: &mut Submodules) {
    // -z: a path as it is, not C-quoted.
    let Some(listed) = git::git(sys, dir, &["ls-files", "-z", "--stage"]) else {
        if !parent.is_empty() {
            s.work
                .push(format!("{parent}: couldn't list its submodules"));
        }
        return;
    };
    // A gitlink: "160000 <sha> <stage>\t<path>".
    let paths = listed
        .split('\0')
        .filter(|e| e.starts_with("160000 "))
        .filter_map(|e| e.split_once('\t').map(|(_, p)| p));
    for p in paths {
        let sm = dir.join(p);
        let dotgit = sm.join(".git");
        if !dotgit.exists() {
            // Not checked out: nothing of it is in the working tree.
            continue;
        }
        s.any = true;
        let name = under(parent, p);
        // Whatever .gitmodules or config say to ignore or not show.
        match git::git_lines(
            sys,
            &sm,
            &[
                "status",
                "--porcelain",
                "--ignore-submodules=none",
                "--untracked-files=normal",
            ],
        ) {
            Some(lines) => s.work.extend(lines.iter().map(|l| format!("{name}: {l}"))),
            None => s.work.push(format!("{name}: couldn't read its status")),
        }
        if dotgit.is_dir() {
            // Its repository is in its working tree, not under the
            // worktree's git dir, so `repos` won't find it.
            commits(sys, &dotgit, &name, s);
            repos(sys, &dotgit.join("modules"), &name, s);
        }
        checked_out(sys, &sm, &name, s);
    }
}

/// The submodule repositories under a `modules` directory (each named by
/// its submodule's name, which may hold `/`, under `parent`), and theirs:
/// each one's commits on no remote. Covers one that isn't checked out, too.
fn repos(sys: &dyn Sys, dir: &Path, parent: &str, s: &mut Submodules) {
    let Ok(entries) = fs::read_dir(dir) else {
        if dir.exists() {
            s.work.push(format!("couldn't read {}", dir.display()));
        }
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_dir() {
            continue;
        }
        let name = under(parent, &e.file_name().to_string_lossy());
        if path.join("HEAD").is_file() {
            commits(sys, &path, &name, s);
            repos(sys, &path.join("modules"), &name, s);
        } else {
            // Part of a name with a `/` in it.
            repos(sys, &path, &name, s);
        }
    }
}

/// The commits in repository `gitdir` that no remote-tracking ref reaches:
/// gone with it. `--all` takes in its branches, tags, stash and `HEAD`
/// (a submodule is usually detached); `--reflog`, a commit `HEAD` has
/// moved off since (as `git submodule update` leaves one made on a
/// detached `HEAD`).
fn commits(sys: &dyn Sys, gitdir: &Path, name: &str, s: &mut Submodules) {
    match git::git(
        sys,
        gitdir,
        &[
            "rev-list",
            "--count",
            "--all",
            "--reflog",
            "--not",
            "--remotes",
        ],
    )
    .and_then(|n| n.parse::<u64>().ok())
    {
        Some(0) => {}
        Some(1) => s.work.push(format!("{name}: 1 commit on no remote")),
        Some(n) => s.work.push(format!("{name}: {n} commits on no remote")),
        None => s.work.push(format!("{name}: couldn't read its commits")),
    }
}
