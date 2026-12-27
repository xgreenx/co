//! The `co` binary: tracing on standard error, then the command line, run.

#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

use co_cli::Cli;
use std::{
    io::{
        self,
        IsTerminal,
        Write as _,
    },
    process::ExitCode,
};
use tracing_subscriber::{
    EnvFilter,
    filter::LevelFilter,
};

fn main() -> ExitCode {
    // `co callers make` has cargo call this program in the compiler's place.
    if let Some(error) = co_callers::hand_over() {
        // Standard error may be closed; cargo reads the exit code.
        writeln!(io::stderr(), "the clippy did not start: {error}").ok();
        return ExitCode::FAILURE;
    }
    // Hooks and mods read co's standard error, so it carries warnings and errors unless RUST_LOG asks for more, and
    // colours only on a terminal.
    let (filter, unread) = match EnvFilter::builder()
        .with_default_directive(LevelFilter::WARN.into())
        .from_env()
    {
        Ok(filter) => (filter, None),
        Err(e) => (EnvFilter::new("warn"), Some(e)),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .init();
    if let Some(e) = unread {
        tracing::warn!(error = %e, "RUST_LOG is no filter: logging warnings and errors");
    }
    let (cli, ran) = Cli::timed();
    let code = cli.run();
    ran.note(code);
    code
}
