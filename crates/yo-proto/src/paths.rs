//! Where yo keeps its state, the rule in one place for yo-core and the app
//! alike (the app links no yo-core). It reads no environment: the caller
//! passes what it read.

use std::path::{Path, PathBuf};

/// yo's state directory: `$XDG_STATE_HOME/yo` when it's set and not empty,
/// else `HOME/.local/state/yo`. The caller reads the variable (yo-proto
/// reads no environment).
pub fn state_dir(xdg_state_home: Option<&str>, home: &Path) -> PathBuf {
    match xdg_state_home.filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x).join("yo"),
        None => home.join(".local/state/yo"),
    }
}

/// The app's socket: `app/app.sock` in the state directory. Its directory
/// is `0700`.
pub fn app_socket(state: &Path) -> PathBuf {
    state.join("app").join("app.sock")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_is_xdgs_when_set_else_homes() {
        let home = Path::new("/h");
        assert_eq!(state_dir(Some("/x"), home), PathBuf::from("/x/yo"));
        assert_eq!(
            state_dir(Some(""), home),
            PathBuf::from("/h/.local/state/yo")
        );
        assert_eq!(state_dir(None, home), PathBuf::from("/h/.local/state/yo"));
        let state = state_dir(None, home);
        assert_eq!(
            app_socket(&state),
            PathBuf::from("/h/.local/state/yo/app/app.sock")
        );
    }
}
