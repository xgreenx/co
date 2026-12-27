//! `co pr apart`: a finished branch that goes in by itself, not in one PR with others that wait for a place.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    Repo,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_watch::crowded::{
    ApartRoute,
    PutFirst,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        Print,
    },
};

/// Have a finished branch that waits for a place go in by itself (team lead), not in one PR with others in line: for a
/// change on which a finding would hold the others for long.
#[derive(Debug, Args)]
pub struct ApartArgs {
    /// The branch, as it waits in line
    branch: String,
    /// Its repository, where the branch waits in the lines of several
    #[arg(long, value_name = "OWNER/NAME")]
    repo: Option<Repo>,
    /// Why no other goes with it
    #[arg(long)]
    because: String,
}

impl Command for ApartArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let ApartArgs {
            branch,
            repo,
            because,
        } = self;
        let put = PutFirst {
            branch,
            repo,
            because,
        };
        ask::<ApartRoute>(ctx.company.daemon()?, &put, ANSWER)?;
        let branch = &put.branch;
        ctx.out
            .print(format_args!("{branch} goes in by itself\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
