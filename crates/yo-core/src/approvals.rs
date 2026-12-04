//! yo's side of the app's socket (`<state>/app/app.sock`, which `yo app`
//! listens on while it runs). For now only whether the app runs, so the
//! hook leaves notifying to it; phase 6's approvals add the requests.

use crate::paths::Paths;
use crate::sys::Sys;

/// Whether `yo app` is running: something accepts a connection on its
/// socket. Nothing is sent. A process posing as the app gets nothing from
/// this but yo's own notification left out.
pub fn app_runs(sys: &dyn Sys, paths: &Paths) -> bool {
    sys.listening(&paths.app_socket())
}
