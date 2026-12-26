//! `co pr hold`: a pull request kept from merging.

use std::process::ExitCode;

use clap::Args;
use co_core::daemon::ask;
use co_core::{MANAGER, PullRequestRef, Refusal};
use co_messages::queue::{HoldPr, HoldRoute, QueueCheck, Stop};
use co_store::called::called;

use crate::cmd::msg::{ANSWER, Print};
use crate::{Checked, Command, Context};

/// Keep a PR from merging, at this head and every later one, until you or the manager let it go: for a finding that
/// comes after its approvals. A second hold of yours takes the first one's place.
#[derive(Debug, Args)]
pub struct HoldArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// Why it must not merge, for whoever is refused the merge.
    #[arg(long)]
    reason: String,
}

impl Command for HoldArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Hold)
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let HoldArgs { url, reason } = self;
        let hold = HoldPr { pr: url, reason };
        ask::<HoldRoute>(ctx.company.daemon()?, &hold, ANSWER)?;
        let pr = &hold.pr;
        ctx.out.print(format_args!(
            "held {pr}, at every head, until you or the {} run co pr unhold {pr}\n",
            called(MANAGER)
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}
