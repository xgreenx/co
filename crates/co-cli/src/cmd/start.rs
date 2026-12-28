//! `co start`: a program that runs as a member.

use std::{
    ffi::OsString,
    os::unix::process::CommandExt as _,
    process::{
        self,
        ExitCode,
    },
};

use clap::Args;
use co_core::{
    MemberName,
    Refusal,
    daemon::ask,
};
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        daemon::starts::{
            Start,
            StartRoute,
        },
        msg::{
            ANSWER,
            Print as _,
        },
        roles::CHECKOUT,
    },
};

/// `co start <role> [--name <name>] -- <program> [<argument>]...`
#[derive(Debug, Args)]
pub struct StartArgs {
    /// The member's role.
    pub role: String,
    /// The member's name, which messages to it go to; without it the role and the first free number, such as `reviewer-1`.
    #[arg(long)]
    pub name: Option<MemberName>,
    /// The program and its arguments.
    #[arg(required = true, last = true)]
    pub program: Vec<OsString>,
}

impl Command for StartArgs {
    /// Nobody is a member yet whose messages could wait.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Puts the program in this process's place, which the daemon recorded; it returns only when that fails.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let StartArgs {
            role,
            name,
            program,
        } = self;
        let mut words = program.into_iter();
        let program = words
            .next()
            .ok_or_else(|| Refusal::new("co start: no program to run"))?;
        let start = Start { role, name };
        let name = ask::<StartRoute>(ctx.company.daemon()?, &start, ANSWER)?;
        ctx.out.print(format_args!(
            "{} runs as {name}. In it, `co staff card` prints the role and how it works.\n",
            program.display()
        ))?;
        // `bin/co` set the variable for this call alone: a co that the program runs from another checkout serves its own.
        let failed = process::Command::new(&program)
            .args(words)
            .env_remove(CHECKOUT)
            .exec();
        Err(Refusal::new(format!(
            "co start: {}: {failed}",
            program.display()
        )))
    }
}
