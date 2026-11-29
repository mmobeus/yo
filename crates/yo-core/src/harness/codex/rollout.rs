//! What a session is doing, from the end of its rollout: whether a turn is
//! going (`task_started`) or done (`task_complete`, `turn_aborted`), when
//! it last wrote anything, how full its context is (`token_count`), and
//! its last prompt and tool (`item_completed`: a `UserMessage`, and a
//! `CommandExecution` or `FileChange`).
//!
//! The format is Codex's own and undocumented (checked against 0.172.0),
//! so anything yo doesn't recognize is skipped, and a rollout that says
//! nothing yo knows leaves the session `running`. A pending permission
//! prompt isn't written here at all: that comes from yo's hook.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::harness::LiveStatus;

/// How much is read at a time, from the end.
const CHUNK: u64 = 64 * 1024;
/// How much of a rollout is read at most: a turn's lines can be large
/// (a tool's output), but past this the turn's start is too far back.
const MOST: u64 = 8 * 1024 * 1024;
/// What Codex leaves out of the context it counts as used (its
/// `BASELINE_TOKENS`: the instructions every turn starts with).
const BASELINE: f64 = 12_000.0;

/// What the end of a rollout says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tail {
    /// Working (a turn going) or idle (the last one done).
    pub status: Option<LiveStatus>,
    /// When that turn started or ended, in unix seconds.
    pub since: Option<i64>,
    /// When it last wrote a line, in unix ms.
    pub updated_ms: Option<i64>,
    /// How full its context is, in percent, the way Codex's status line
    /// counts it.
    pub context_pct: Option<f32>,
    /// What the person last typed (not the context Codex adds to it).
    pub prompt: Option<String>,
    /// The last tool call done, and what it was about: `shell` and its
    /// command, or `apply_patch` and the files, from `cwd` where inside it.
    pub tool: Option<String>,
    pub tool_summary: Option<String>,
}

impl Tail {
    fn done(&self) -> bool {
        self.status.is_some()
            && self.context_pct.is_some()
            && self.prompt.is_some()
            && self.tool.is_some()
    }
}

/// The end of the rollout at `path`, of a session in `cwd`. Nothing, for
/// one that can't be read.
pub fn read(path: &Path, cwd: &Path) -> Tail {
    let mut tail = Tail::default();
    let _ = scan(path, &mut |line| visit(&mut tail, line, cwd));
    tail
}

/// Takes in one line, the latest first. Whether that's enough.
fn visit(tail: &mut Tail, line: &[u8], cwd: &Path) -> bool {
    let Ok(v) = serde_json::from_slice::<Value>(line) else {
        return false;
    };
    let ts = v["timestamp"].as_str().and_then(unix_ms);
    if tail.updated_ms.is_none() {
        tail.updated_ms = ts;
    }
    if v["type"] != "event_msg" {
        return false;
    }
    let p = &v["payload"];
    match p["type"].as_str() {
        Some(t @ ("task_started" | "task_complete" | "turn_aborted")) if tail.status.is_none() => {
            tail.status = Some(if t == "task_started" {
                LiveStatus::Working
            } else {
                LiveStatus::Idle
            });
            tail.since = ts.map(|ms| ms.div_euclid(1000));
        }
        Some("token_count") if tail.context_pct.is_none() => {
            tail.context_pct = context_pct(&p["info"]);
        }
        Some("item_completed") => item(tail, &p["item"], cwd),
        _ => {}
    }
    tail.done()
}

/// A finished item: the person's message, or a tool call. Others (Codex's
/// own messages, its reasoning, kinds yo doesn't know) say nothing.
fn item(tail: &mut Tail, it: &Value, cwd: &Path) {
    let some = |s: String| Some(s).filter(|s| !s.trim().is_empty());
    match it["type"].as_str() {
        Some("UserMessage") if tail.prompt.is_none() => {
            // Its text parts; a skill it names is a part of its own.
            let text: Vec<&str> = parts(&it["content"])
                .filter(|c| c["type"] == "text")
                .filter_map(|c| c["text"].as_str())
                .collect();
            tail.prompt = some(text.join(" "));
        }
        Some("CommandExecution") if tail.tool.is_none() => {
            tail.tool = Some("shell".into());
            tail.tool_summary = command(&it["command"]).and_then(some);
        }
        Some("FileChange") if tail.tool.is_none() => {
            tail.tool = Some("apply_patch".into());
            let files: Vec<String> = it["changes"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys())
                .map(|f| from(cwd, f))
                .collect();
            tail.tool_summary = some(files.join(", "));
        }
        _ => {}
    }
}

fn parts(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

/// The command Codex ran: the script handed to `sh -c` (`-lc`, as Codex
/// runs it), else the words joined.
fn command(argv: &Value) -> Option<String> {
    let words: Vec<&str> = parts(argv).filter_map(Value::as_str).collect();
    match words.iter().position(|w| matches!(*w, "-c" | "-lc")) {
        Some(i) => words.get(i + 1).map(|s| (*s).to_string()),
        None => Some(words.join(" ")).filter(|s| !s.is_empty()),
    }
}

/// `file` from `cwd` when it's inside it, so what's cut to fit isn't the
/// file's name.
fn from(cwd: &Path, file: &str) -> String {
    Path::new(file)
        .strip_prefix(cwd)
        .ok()
        .filter(|rest| !cwd.as_os_str().is_empty() && !rest.as_os_str().is_empty())
        .map_or_else(|| file.to_string(), |r| r.to_string_lossy().into_owned())
}

/// Codex's own count: the last response's tokens against the window, both
/// less [`BASELINE`].
fn context_pct(info: &Value) -> Option<f32> {
    let window = info["model_context_window"].as_f64()?;
    let used = info["last_token_usage"]["total_tokens"].as_f64()?;
    if !window.is_finite() || !used.is_finite() || window <= BASELINE || used < 0.0 {
        return None;
    }
    let pct = (used - BASELINE).max(0.0) / (window - BASELINE) * 100.0;
    Some(pct.clamp(0.0, 100.0) as f32)
}

/// Hands each whole line of the file to `f`, the last first, until `f`
/// says that's enough or [`MOST`] bytes have been read. A line cut by
/// that limit isn't handed on.
fn scan(path: &Path, f: &mut dyn FnMut(&[u8]) -> bool) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let mut end = file.metadata()?.len();
    let mut read = 0;
    // The start of a line whose beginning is further back.
    let mut carry: Vec<u8> = Vec::new();
    while end > 0 && read < MOST {
        let start = end.saturating_sub(CHUNK);
        let mut chunk = vec![0; usize::try_from(end - start).unwrap_or(0)];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut chunk)?;
        read += end - start;
        chunk.extend_from_slice(&carry);
        let (head, body) = match (start, chunk.iter().position(|b| *b == b'\n')) {
            (0, _) => (Vec::new(), &chunk[..]),
            (_, Some(i)) => (chunk[..i].to_vec(), &chunk[i + 1..]),
            (_, None) => (chunk.clone(), &[][..]),
        };
        for line in body.rsplit(|b| *b == b'\n') {
            if !line.is_empty() && f(line) {
                return Ok(());
            }
        }
        carry = head;
        end = start;
    }
    Ok(())
}

/// `2026-11-29T17:01:59.014Z` as unix ms.
fn unix_ms(ts: &str) -> Option<i64> {
    let secs = super::unix_secs(ts)?;
    let frac = ts.strip_suffix('Z')?.split_once('.').map_or("", |(_, f)| f);
    let ms = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        if !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        format!("{digits:0<3}").parse::<i64>().ok()?
    };
    Some(secs * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::fake::TempDir;

    fn line(ts: &str, payload: &str) -> String {
        format!(r#"{{"timestamp":"{ts}","type":"event_msg","payload":{payload}}}"#)
    }

    fn tail_of(lines: &[String]) -> Tail {
        let t = TempDir::new().unwrap();
        let p = t.path().join("r.jsonl");
        fs::write(&p, lines.join("\n") + "\n").unwrap();
        read(&p, Path::new("/w"))
    }

    const TOKENS: &str = r#"{"type":"token_count","info":{"last_token_usage":{"total_tokens":59000},"model_context_window":200000},"rate_limits":{}}"#;

    #[test]
    fn a_turn_going_and_a_turn_done() {
        let started = line("2026-11-29T17:01:59.014Z", r#"{"type":"task_started"}"#);
        let item = r#"{"timestamp":"2026-11-29T17:02:01.5Z","type":"response_item","payload":{"type":"message"}}"#;
        let going = tail_of(&[
            started.clone(),
            line("2026-11-29T17:02:00Z", TOKENS),
            item.into(),
        ]);
        assert_eq!(going.status, Some(LiveStatus::Working));
        assert_eq!(going.since, Some(1_795_971_719));
        assert_eq!(going.updated_ms, Some(1_795_971_721_500));
        // (59000 - 12000) / (200000 - 12000)
        assert_eq!(going.context_pct, Some(25.0));

        for end in ["task_complete", "turn_aborted"] {
            let done = tail_of(&[
                started.clone(),
                line("2026-11-29T17:02:00Z", TOKENS),
                line(
                    "2026-11-29T17:02:04.077Z",
                    &format!(r#"{{"type":"{end}"}}"#),
                ),
            ]);
            assert_eq!(done.status, Some(LiveStatus::Idle), "{end}");
            assert_eq!(done.since, Some(1_795_971_724));
            assert_eq!(done.updated_ms, Some(1_795_971_724_077));
        }
    }

    #[test]
    fn what_it_doesnt_know_says_nothing() {
        let odd = tail_of(&[
            r#"{"timestamp":"2026-11-29T17:01:59Z","type":"session_meta","payload":{}}"#.into(),
            line("2026-11-29T17:02:00Z", r#"{"type":"task_whatever"}"#),
            "not json".into(),
            line(
                "2026-11-29T17:02:01Z",
                r#"{"type":"token_count","info":null}"#,
            ),
        ]);
        assert_eq!(odd.status, None);
        assert_eq!(odd.context_pct, None);
        assert_eq!(
            odd.updated_ms,
            Some(1_795_971_721_000),
            "the last line that parses"
        );
        assert_eq!(
            read(Path::new("/nowhere/r.jsonl"), Path::new("/w")),
            Tail::default()
        );
    }

    fn done(item: &str) -> String {
        line(
            "2026-11-29T17:02:00Z",
            &format!(r#"{{"type":"item_completed","thread_id":"t","turn_id":"u","item":{item}}}"#),
        )
    }

    #[test]
    fn the_last_prompt_and_tool() {
        // As Codex 0.172.0 writes them; the context it adds is a
        // `response_item` of the person's role, not an item.
        let context = r#"{"timestamp":"2026-11-29T17:01:59Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>"}]}}"#;
        let old = done(
            r#"{"type":"UserMessage","id":"1","content":[{"type":"text","text":"an older one","text_elements":[]}]}"#,
        );
        let typed = done(
            r#"{"type":"UserMessage","id":"2","content":[{"type":"text","text":"$yo-title\nrenamed","text_elements":[]},{"type":"skill","name":"yo-title","path":"/s/SKILL.md"}]}"#,
        );
        let shell = done(
            r#"{"type":"CommandExecution","id":"3","command":["/bin/zsh","-lc","yo title 'renamed'"],"cwd":"file:///w","status":"completed","aggregated_output":"ok","exit_code":0}"#,
        );
        let patch = done(
            r#"{"type":"FileChange","id":"4","changes":{"/w/src/a.rs":{"type":"update","unified_diff":"@@"},"/elsewhere/b.rs":{"type":"add"}},"status":"completed"}"#,
        );
        let said =
            done(r#"{"type":"AgentMessage","id":"5","content":[{"type":"Text","text":"done"}]}"#);

        let t = tail_of(&[
            old.clone(),
            typed.clone(),
            shell.clone(),
            said.clone(),
            context.into(),
        ]);
        assert_eq!(t.prompt.as_deref(), Some("$yo-title\nrenamed"));
        assert_eq!(t.tool.as_deref(), Some("shell"));
        assert_eq!(t.tool_summary.as_deref(), Some("yo title 'renamed'"));

        let t = tail_of(&[shell, typed, patch, said]);
        assert_eq!(t.tool.as_deref(), Some("apply_patch"));
        assert_eq!(t.tool_summary.as_deref(), Some("/elsewhere/b.rs, src/a.rs"));

        // A turn with no tool yet keeps the last one; none at all is none.
        let t = tail_of(&[old]);
        assert_eq!(t.prompt.as_deref(), Some("an older one"));
        assert_eq!((t.tool, t.tool_summary), (None, None));
    }

    #[test]
    fn odd_items_say_nothing() {
        let t = tail_of(&[
            done(r#"{"type":"CommandExecution","command":"not a list"}"#),
            done(r#"{"type":"UserMessage","content":[{"type":"text","text":"  "}]}"#),
            done(r#"{"type":"FileChange","changes":[]}"#),
            done(r#"{"type":"SomethingNew","tool":"x"}"#),
            done("null"),
        ]);
        assert_eq!(t.prompt, None, "blank isn't a prompt");
        assert_eq!(t.tool.as_deref(), Some("apply_patch"), "the latest tool");
        assert_eq!(t.tool_summary, None);
        assert_eq!(
            command(&serde_json::json!(["ls", "-a"])).as_deref(),
            Some("ls -a")
        );
        assert_eq!(command(&serde_json::json!(["sh", "-c"])), None);
    }

    #[test]
    fn a_turn_further_back_than_one_read_is_found() {
        // Lines longer than a chunk, and one longer than all of them.
        let big = format!(
            r#"{{"timestamp":"2026-11-29T17:02:00Z","type":"response_item","payload":{{"output":"{}"}}}}"#,
            "x".repeat(usize::try_from(CHUNK).unwrap() * 3)
        );
        let t = tail_of(&[
            line("2026-11-29T17:01:59Z", r#"{"type":"task_started"}"#),
            big.clone(),
            big,
        ]);
        assert_eq!(t.status, Some(LiveStatus::Working));
        assert_eq!(t.updated_ms, Some(1_795_971_720_000));
    }

    #[test]
    fn times() {
        assert_eq!(unix_ms("2026-11-29T17:01:59Z"), Some(1_795_971_719_000));
        assert_eq!(unix_ms("2026-11-29T17:01:59.5Z"), Some(1_795_971_719_500));
        assert_eq!(
            unix_ms("2026-11-29T17:01:59.123456Z"),
            Some(1_795_971_719_123)
        );
        assert_eq!(unix_ms("2026-11-29T17:01:59.x1Z"), None);
        assert_eq!(unix_ms("2026-11-29T17:01:59"), None);
    }
}
