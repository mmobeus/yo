//! Tauri's build step, with the app's own commands declared, so the UI
//! may call only those its capability grants (capabilities/main.json).

fn main() {
    let commands = tauri_build::AppManifest::new().commands(&["look", "focus"]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(commands))
        .expect("tauri-build");
}
