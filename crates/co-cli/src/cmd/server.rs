//! `co server`: the part of a machine that builds for others.

use std::{
    env,
    io::{
        self,
        Write as _,
    },
    os::fd::AsFd as _,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::System;
use co_run::{
    Server,
    ServerError,
};

/// `co server`.
#[derive(Debug, Subcommand)]
pub enum ServerCommand {
    /// Does one run: its order and its files come by standard input, whose end ends it, and its log goes to standard output. The
    /// exit code is the command's, and 252 says that its time was over, 253 that it met its memory limit, and 255 that it was
    /// lost.
    Run(ServeArgs),
}

/// `co server run`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// How much of the machine's memory it may take, in percent.
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u8).range(1..=100))]
    memory: Option<u8>,
}

impl ServerCommand {
    /// Runs it on a machine that has no company.
    pub(crate) fn alone(&self) -> ExitCode {
        let ServerCommand::Run(args) = self;
        let code = args.serve().unwrap_or_else(|error| {
            // Either may be closed; the exit code still says it.
            writeln!(io::stdout(), "refused: {error}").ok();
            writeln!(io::stderr(), "co server: {error}").ok();
            2
        });
        ExitCode::from(code)
    }
}

impl ServeArgs {
    fn serve(&self) -> Result<u8, ServerError> {
        if let Some(memory) = self.memory {
            // It comes back without the word, within the limit.
            match Server::limited(memory, &["server", "run"])? {}
        }
        let output = io::stdout().as_fd().try_clone_to_owned();
        let output = output.map_err(ServerError::Caller)?;
        let own = env::current_exe().map_err(ServerError::Caller)?;
        if let Some(folder) = own.parent() {
            Server::renews(folder)?;
        }
        Ok(Server::here()?.answers(io::stdin(), output, &System::default()))
    }
}
