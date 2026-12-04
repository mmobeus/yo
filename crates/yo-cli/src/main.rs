//! The yo command line, thin over yo-core.

use std::sync::Arc;

use yo_core::sys::RealSys;

mod cli;
mod ledger_cmds;
mod mcp;
mod render;
mod run;
mod setup;
mod teardown;

#[cfg(test)]
mod tests;

/// Stdin, as far as a payload goes: a tool's whole output comes with its
/// hook, hence the size.
fn payload() -> String {
    let mut payload = String::new();
    let _ = std::io::Read::read_to_string(
        &mut std::io::Read::take(std::io::stdin().lock(), 64 << 20),
        &mut payload,
    );
    payload
}

fn main() {
    let cli = cli::Cli::from_args(std::env::args_os()).unwrap_or_else(|e| e.exit());
    // A hook's or a status line's payload is on stdin. Neither ever fails,
    // or prints anything but a permission prompt's decision (Claude would
    // hand a hook's other output to the model): they must not get in a
    // session's way.
    match &cli.command {
        Some(cli::Command::Hook { harness }) => {
            let out = yo_core::events::hook(Arc::new(RealSys), harness.as_deref(), &payload());
            if let Some(w) = out.warning {
                eprintln!("{w}");
            }
            if let Some(p) = out.print {
                println!("{p}");
            }
            return;
        }
        Some(cli::Command::Usage) => {
            yo_core::events::usage(&RealSys, &payload());
            return;
        }
        Some(cli::Command::Mcp) => {
            // Stdout is the protocol's: nothing else may be written there.
            let cwd = std::env::current_dir().unwrap_or_else(|_| "/".into());
            let served = mcp::serve(
                Arc::new(RealSys),
                &cwd,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout().lock(),
            );
            std::process::exit(i32::from(served.is_err()));
        }
        _ => {}
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| "/".into());
    if let Some(cli::Command::Api) = &cli.command {
        // Stdout is the API's: nothing else is written there.
        let code = run::api(
            Arc::new(RealSys),
            &cwd,
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            &mut std::io::stderr().lock(),
        );
        std::process::exit(code);
    }
    let code = run::run(
        &cli,
        Arc::new(RealSys),
        &cwd,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::exit(code);
}
