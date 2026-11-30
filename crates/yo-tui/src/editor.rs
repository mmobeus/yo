//! Writing a brief in the person's editor: a temporary file, opened in
//! `$VISUAL` or `$EDITOR`, whose contents come back. Only the terminal's
//! part; what the brief starts is the API's.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// The editor to run: `$VISUAL`, else `$EDITOR`, else `vi`, as git picks
/// (though git runs it through a shell, and this doesn't).
pub fn command() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "vi".into())
}

/// Opens `editor` on a new file holding `seed` (a brief kept from a start
/// that failed, or nothing), and what it holds once the editor exits,
/// trailing blanks cut: `None` when that's empty, which cancels. A new
/// brief left unchanged is empty too. The file is the person's alone
/// (0600), and removed after.
///
/// `editor` is words split at whitespace (`code --wait` works), run with
/// the file's path after them, with no shell between: nothing in it, or in
/// the path, is interpreted.
pub fn edit(editor: &str, seed: &str) -> Result<Option<String>, String> {
    let path = temp_path();
    let made = write_new(&path, seed);
    let out = made.and_then(|()| run(editor, &path)).and_then(|()| {
        fs::read_to_string(&path).map_err(|e| format!("couldn't read {}: {e}", path.display()))
    });
    let _ = fs::remove_file(&path);
    Ok(written(&out?))
}

/// The brief in `text`, or `None` when nothing was written.
fn written(text: &str) -> Option<String> {
    let text = text.trim_end();
    (!text.trim().is_empty()).then(|| text.to_string())
}

fn temp_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    std::env::temp_dir().join(format!("yo-brief-{}-{nanos}.md", std::process::id()))
}

/// A file that wasn't there before, so nothing else's is written over.
fn write_new(path: &Path, seed: &str) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut f| f.write_all(seed.as_bytes()))
        .map_err(|e| format!("couldn't make {}: {e}", path.display()))
}

fn run(editor: &str, path: &Path) -> Result<(), String> {
    let mut words = editor.split_whitespace();
    let program = words.next().ok_or("no editor to run")?;
    let status = Command::new(program)
        .args(words)
        .arg(path)
        .status()
        .map_err(|e| format!("couldn't run {editor}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{editor} exited with {status}: nothing started"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_editor_wrote_comes_back_and_the_file_goes() {
        // An "editor" that writes two lines, and says where it wrote.
        let dir = std::env::temp_dir().join(format!("yo-editor-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let said = dir.join("path");
        let script = dir.join("ed.sh");
        fs::write(
            &script,
            format!(
                "printf 'line one\\n\\nline \"two\"\\n' > \"$2\"; echo \"$2\" > '{}'\n",
                said.display()
            ),
        )
        .unwrap();
        // Its words, and the file after them.
        let got = edit(&format!("sh  {} --wait", script.display()), "").unwrap();
        assert_eq!(got.as_deref(), Some("line one\n\nline \"two\""));
        let path = fs::read_to_string(&said).unwrap();
        assert!(!Path::new(path.trim()).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_cancels_a_seed_comes_back_and_a_failing_editor_says_so() {
        assert_eq!(edit("true", ""), Ok(None));
        assert_eq!(edit("true", "kept\n"), Ok(Some("kept".into())));
        assert_eq!(edit("cp /dev/null", "kept\n"), Ok(None));
        assert_eq!(edit(" ", "").unwrap_err(), "no editor to run");
        let e = edit("false", "").unwrap_err();
        assert!(e.starts_with("false exited with"), "{e}");
        assert!(e.ends_with("nothing started"), "{e}");
    }

    #[test]
    fn blanks_are_nothing_written() {
        assert_eq!(written(" \n\t"), None);
        assert_eq!(written("  a\nb\n\n"), Some("  a\nb".into()));
    }
}
