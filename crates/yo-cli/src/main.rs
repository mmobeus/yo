//! The yo command line, thin over yo-core.

use std::sync::Arc;

use clap::Parser;
use yo_core::sys::RealSys;

mod cli;
mod ledger_cmds;
mod render;
mod run;
mod setup;
mod teardown;

#[cfg(test)]
mod tests;

fn main() {
    let cli = cli::Cli::parse();
    if let Some(cli::Command::Hook { harness }) = &cli.command {
        // The payload is on stdin. Never fails, and prints nothing (Claude
        // would hand it to the model): a hook must not get in a session's
        // way. A tool's whole output comes with its hook, hence the size.
        let mut payload = String::new();
        let _ = std::io::Read::read_to_string(
            &mut std::io::Read::take(std::io::stdin().lock(), 64 << 20),
            &mut payload,
        );
        yo_core::events::hook(Arc::new(RealSys), harness.as_deref(), &payload);
        return;
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| "/".into());
    let code = run::run(
        &cli,
        Arc::new(RealSys),
        &cwd,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::exit(code);
}
