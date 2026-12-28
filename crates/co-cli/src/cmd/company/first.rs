//! `co pr first`: a finished branch put first in the line for a place.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    Repo,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_watch::crowded::{
    FirstRoute,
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

/// Put a finished branch before the others that wait for a place among the ready PRs of its repository (team lead). The
/// others read the reason in `co pr state`. What mends the red main branch goes before it still, and whoever was called keeps the place.
#[derive(Debug, Args)]
pub struct FirstArgs {
    /// The branch, as it waits in line
    branch: String,
    /// Its repository, where the branch waits in the lines of several
    #[arg(long, value_name = "OWNER/NAME")]
    repo: Option<Repo>,
    /// Why it cannot wait its turn
    #[arg(long)]
    because: String,
}

impl Command for FirstArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let FirstArgs {
            branch,
            repo,
            because,
        } = self;
        let put = PutFirst {
            branch,
            repo,
            because,
        };
        let before = ask::<FirstRoute>(ctx.company.daemon()?, &put, ANSWER)?;
        let branch = &put.branch;
        ctx.out.print(format_args!(
            "{branch} goes first in line now, {before} before it\n"
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}
