//! The window's grants: least privilege, pinned.

include!("commands.rs");

#[test]
fn the_window_is_granted_only_the_apps_commands_and_listening_for_its_looks() {
    let main: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    assert_eq!(main["windows"], serde_json::json!(["main"]));
    let mut granted: Vec<&str> = main["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().expect("a permission by name, with no scope"))
        .collect();
    granted.sort_unstable();
    let mut want = vec!["core:event:allow-listen", "core:event:allow-unlisten"];
    let commands: Vec<String> = COMMANDS.iter().map(|c| format!("allow-{c}")).collect();
    want.extend(commands.iter().map(String::as_str));
    want.sort_unstable();
    assert_eq!(granted, want);
    assert_eq!(
        COMMANDS,
        [
            "look",
            "focus",
            "send",
            "resume",
            "preview",
            "down",
            "options",
            "start",
            "messages",
            "history",
            "approvals",
            "answer"
        ]
    );
}

#[test]
fn the_handler_handles_exactly_the_declared_commands() {
    // generate_handler! takes the functions themselves, not names, so its
    // list is read from main.rs and held to COMMANDS.
    let main = include_str!("main.rs");
    let at = main.find("generate_handler![").unwrap() + "generate_handler![".len();
    let list = &main[at..at + main[at..].find(']').unwrap()];
    // Each by its name, whatever module it's in.
    let handled: Vec<&str> = list
        .split(',')
        .map(|f| f.trim().rsplit("::").next().unwrap())
        .collect();
    assert_eq!(handled, COMMANDS);
}
