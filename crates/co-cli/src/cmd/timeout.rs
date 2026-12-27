//! `co timeout`: a command run for a limited time, as `bin/shims/timeout` hands it over.

use std::{
    ffi::OsString,
    io::{
        self,
        Write as _,
    },
    process::{
        self,
        ExitCode,
    },
};

use clap::Args;
use co_command::shim::{
    Limit,
    StopSignal,
    Timeout,
};
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
    cmd::roles::CHECKOUT,
};

/// `co timeout [-k <time>] [-s <signal>] <time> <command> [<argument>]...`
#[derive(Debug, Args)]
pub struct TimeoutArgs {
    /// Kills the group this long after its signal, when the command still runs.
    #[arg(short, long, value_name = "TIME")]
    kill_after: Option<Limit>,
    /// The signal the group gets, by name or number.
    #[arg(short, long, default_value = "TERM")]
    signal: StopSignal,
    /// How long the command may run: seconds, or a number with s, m, h or d after it; 0 is no limit.
    #[arg(value_name = "TIME")]
    limit: Limit,
    /// The command and its arguments.
    #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<OsString>,
}

impl Command for TimeoutArgs {
    /// It writes nothing of the company's, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        _ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let mut words = self.command.into_iter();
        let program = words
            .next()
            .ok_or_else(|| Refusal::new("co timeout: no command to run"))?;
        let timeout = Timeout {
            limit: self.limit,
            signal: self.signal,
            kill_after: self.kill_after,
        };
        // `bin/co` set the variable for this call alone: a co the command runs from another checkout serves its own.
        let code = timeout
            .run(
                process::Command::new(program)
                    .args(words)
                    .env_remove(CHECKOUT),
            )
            .unwrap_or_else(|e| {
                // Standard error may be closed; the exit code still says the command did not run.
                writeln!(io::stderr(), "timeout: {e}").ok();
                e.code()
            });
        Ok(ExitCode::from(code))
    }
}
