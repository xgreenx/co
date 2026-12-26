//! `co claude`: Claude Code, started as co itself starts it.

use std::{
    ffi::OsString,
    os::unix::process::CommandExt as _,
    process::{
        self,
        ExitCode,
    },
};

use clap::Args;
use co_core::Refusal;
use co_messages::queue::QueueCheck;
use co_usage::SignedIn as _;

use crate::{
    Checked,
    Command,
    Context,
    cmd::roles::CHECKOUT,
};

/// `co claude [<argument>]...`
#[derive(Debug, Args)]
pub struct ClaudeArgs {
    /// Claude Code's own arguments.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<OsString>,
}

impl Command for ClaudeArgs {
    /// It writes nothing of the company's, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Puts Claude Code in this process's place; it returns only when that fails.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let program = ctx.company.home()?.claude();
        // `bin/co` set the variable for this call alone: a co that claude runs from another checkout serves its own.
        let failed = process::Command::new(&program)
            .args(self.args)
            .envs(ctx.company.env().clone().signed_in().0)
            .env_remove(CHECKOUT)
            .exec();
        Err(Refusal::new(format!(
            "co claude: {}: {failed}",
            program.display()
        )))
    }
}
