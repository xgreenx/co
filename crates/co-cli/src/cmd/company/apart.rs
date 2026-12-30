//! `co pr apart`: a finished branch that goes in by itself, not in one PR with others.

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

/// Have a finished branch go in by itself (team lead or manager), not in one PR with others: for a change on which a finding
/// would hold the others for long, or that can't wait for them. One that waits in no line may then open its own PR, a draft
/// too, beside one that changes the same files. That ends once its PR merged or closed, or the branch is deleted.
#[derive(Debug, Args)]
pub struct ApartArgs {
    /// The branch
    branch: String,
    /// Its repository, where the branch waits in no line for a place, or in several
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
