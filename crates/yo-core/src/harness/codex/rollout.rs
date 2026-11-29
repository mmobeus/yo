//! What a session is doing, from the end of its rollout: whether a turn is
//! going (`task_started`) or done (`task_complete`, `turn_aborted`), when
//! it last wrote anything, and how full its context is (`token_count`).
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
}

/// The end of the rollout at `path`. Nothing, for one that can't be read.
pub fn read(path: &Path) -> Tail {
    let mut tail = Tail::default();
    let _ = scan(path, &mut |line| visit(&mut tail, line));
    tail
}

/// Takes in one line, the latest first. Whether that's enough.
fn visit(tail: &mut Tail, line: &[u8]) -> bool {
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
        _ => {}
    }
    tail.status.is_some() && tail.context_pct.is_some()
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
        read(&p)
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
        assert_eq!(read(Path::new("/nowhere/r.jsonl")), Tail::default());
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
