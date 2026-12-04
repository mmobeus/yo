// The commands the UI may call, and nothing else: build.rs declares them
// to Tauri (so a command not here can't be granted), capabilities/main.json
// grants each (`allow-<name>`), and main.rs's `generate_handler!` handles
// them. Included as text by build.rs and by main.rs's test of the grants.
pub const COMMANDS: &[&str] = &[
    "look", "focus", "send", "resume", "preview", "down", "options", "start", "messages",
    "history",
    "approvals", "answer",
];
