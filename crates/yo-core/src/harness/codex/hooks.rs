//! yo's hooks in Codex's `hooks.json` (`~/.codex/hooks.json`): one command,
//! `'<yo>' _session-hook codex`, for each of [`EVENTS`], which `yo setup`
//! adds when asked and takes out on `--uninstall`. Everything else in the
//! file stays as it is.
//!
//! Codex runs a hook only once it's been approved in its `/hooks` screen,
//! and keys that approval by the hook's place in the file
//! (`<hooks.json>:<event>:<group>:<index>`, the event in snake case), so
//! each of yo's hooks keeps its place: a changed command is changed where
//! it is.

use std::path::Path;

use crate::ojson::OValue;

/// The events yo hooks, as `hooks.json` names them and as Codex's
/// approvals do: `SessionEnd` for the ledger, `PermissionRequest` for
/// "needs you".
pub const EVENTS: &[(&str, &str)] = &[
    ("SessionEnd", "session_end"),
    ("PermissionRequest", "permission_request"),
];

/// What marks a command as yo's hook, whichever yo it names.
const MARK: &str = " _session-hook codex";

/// The hooks' command, for the yo at `exe`.
pub fn command(exe: &Path) -> String {
    format!(
        "{}{MARK}",
        super::super::single_quote(&exe.to_string_lossy())
    )
}

fn is_ours(h: &OValue) -> bool {
    matches!(h.get("command"), Some(OValue::String(c)) if c.ends_with(MARK))
}

fn groups<'a>(v: &'a OValue, event: &str) -> &'a [OValue] {
    v.get("hooks")
        .and_then(|h| h.get(event))
        .and_then(OValue::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Where yo's hook for `event` is (group, index), and its command.
pub fn find(v: &OValue, event: &str) -> Option<(usize, usize, String)> {
    groups(v, event).iter().enumerate().find_map(|(g, group)| {
        let hooks = group.get("hooks").and_then(OValue::as_array)?;
        hooks
            .iter()
            .enumerate()
            .find_map(|(i, h)| match h.get("command") {
                Some(OValue::String(c)) if is_ours(h) => Some((g, i, c.clone())),
                _ => None,
            })
    })
}

/// Each of yo's hooks that's there: its event's approval name, its place
/// and its command.
pub fn found(v: &OValue) -> Vec<(&'static str, usize, usize, String)> {
    EVENTS
        .iter()
        .filter_map(|&(event, key)| find(v, event).map(|(g, i, c)| (key, g, i, c)))
        .collect()
}

/// `v` with each of yo's hooks running `cmd`: changed in place where one
/// is there, else a group of its own at the end of its event. `None` when
/// `v` isn't shaped like a hooks file.
pub fn with_hooks(v: &OValue, cmd: &str) -> Option<OValue> {
    let hook = OValue::Object(vec![
        ("type".into(), OValue::String("command".into())),
        ("command".into(), OValue::String(cmd.into())),
    ]);
    let mut next = v.clone();
    for &(event, _) in EVENTS {
        let groups = next.entry_object("hooks")?;
        if groups.get(event).is_none() {
            groups.insert(event, OValue::Array(Vec::new()));
        }
        let OValue::Array(list) = groups.get_mut(event)? else {
            return None;
        };
        match find(v, event) {
            Some((g, i, _)) => {
                let OValue::Array(hooks) = list.get_mut(g)?.get_mut("hooks")? else {
                    return None;
                };
                hooks[i] = hook.clone();
            }
            None => list.push(OValue::Object(vec![(
                "hooks".into(),
                OValue::Array(vec![hook.clone()]),
            )])),
        }
    }
    Some(next)
}

/// `v` without yo's hooks (and without a group or event they leave
/// empty). `None` when it has none.
pub fn without_hooks(v: &OValue) -> Option<OValue> {
    let mut next = v.clone();
    let mut any = false;
    for &(event, _) in EVENTS {
        let Some((g, i, _)) = find(&next, event) else {
            continue;
        };
        any = true;
        let groups = next.get_mut("hooks")?;
        let OValue::Array(list) = groups.get_mut(event)? else {
            return None;
        };
        let OValue::Array(hooks) = list[g].get_mut("hooks")? else {
            return None;
        };
        hooks.remove(i);
        if hooks.is_empty() {
            list.remove(g);
        }
        if list.is_empty() {
            groups.remove(event);
        }
    }
    any.then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> OValue {
        OValue::parse(s).unwrap()
    }

    #[test]
    fn the_hooks_are_added_beside_others_and_found() {
        let theirs = p(
            r#"{"x":1,"hooks":{"SessionEnd":[{"hooks":[{"type":"command","command":"mine"}]}],"Stop":[]}}"#,
        );
        let cmd = command(Path::new("/opt/yo's/bin/yo"));
        assert_eq!(cmd, "'/opt/yo'\\''s/bin/yo' _session-hook codex");
        let next = with_hooks(&theirs, &cmd).unwrap();
        assert_eq!(
            found(&next),
            [
                ("session_end", 1, 0, cmd.clone()),
                ("permission_request", 0, 0, cmd.clone())
            ]
        );
        let ours = serde_json::to_string(&cmd).unwrap();
        assert_eq!(
            next.to_compact(),
            format!(
                r#"{{"x":1,"hooks":{{"SessionEnd":[{{"hooks":[{{"type":"command","command":"mine"}}]}},{{"hooks":[{{"type":"command","command":{ours}}}]}}],"Stop":[],"PermissionRequest":[{{"hooks":[{{"type":"command","command":{ours}}}]}}]}}}}"#
            )
        );
        // A new yo changes the commands where they are, so Codex's keys
        // for them stay the same.
        let moved = with_hooks(&next, "'/new/yo' _session-hook codex").unwrap();
        let places: Vec<_> = found(&moved)
            .into_iter()
            .map(|(k, g, i, _)| (k, g, i))
            .collect();
        assert_eq!(
            places,
            [("session_end", 1, 0), ("permission_request", 0, 0)]
        );
        assert_eq!(without_hooks(&moved), Some(theirs));
    }

    #[test]
    fn an_older_setup_s_one_hook_gets_the_other_beside_it() {
        let old = p(
            r#"{"hooks":{"SessionEnd":[{"hooks":[{"type":"command","command":"'/yo' _session-hook codex"}]}]}}"#,
        );
        let next = with_hooks(&old, "'/yo' _session-hook codex").unwrap();
        let places: Vec<_> = found(&next)
            .into_iter()
            .map(|(k, g, i, _)| (k, g, i))
            .collect();
        assert_eq!(
            places,
            [("session_end", 0, 0), ("permission_request", 0, 0)]
        );
        assert_eq!(without_hooks(&old), Some(p(r#"{"hooks":{}}"#)));
    }

    #[test]
    fn a_fresh_file_and_a_misshapen_one() {
        let next = with_hooks(&OValue::object(), "'/yo' _session-hook codex").unwrap();
        assert_eq!(
            next.to_compact(),
            r#"{"hooks":{"SessionEnd":[{"hooks":[{"type":"command","command":"'/yo' _session-hook codex"}]}],"PermissionRequest":[{"hooks":[{"type":"command","command":"'/yo' _session-hook codex"}]}]}}"#
        );
        assert_eq!(without_hooks(&next), Some(p(r#"{"hooks":{}}"#)));
        assert_eq!(with_hooks(&p(r#"{"hooks":[]}"#), "c"), None);
        assert_eq!(without_hooks(&p(r#"{"hooks":{}}"#)), None);
    }
}
