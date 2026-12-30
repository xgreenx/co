//! `co pr hold`: a pull request kept from merging.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    MANAGER,
    PullRequestRef,
    Refusal,
    daemon::ask,
};
use co_messages::queue::{
    Finding,
    HoldPr,
    HoldRoute,
    QueueCheck,
    Stop,
};
use co_store::called::called;

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        Print,
    },
};

/// Keep a PR from merging, at this head and every later one, until you or the manager let it go. Its reviews go on, but
/// where the hold stands for a finding: then its seats close until the hold ends. A second hold of yours takes the first
/// one's place, but for one for a finding.
#[derive(Debug, Args)]
pub struct HoldArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// Why it must not merge, for whoever is refused the merge.
    #[arg(long)]
    reason: String,
    /// It stands for a finding of your own: nobody is called to review it meanwhile.
    #[arg(long, conflicts_with = "finding_of")]
    finding: bool,
    /// The member whose finding it stands for, or the message that tells it, such as `M-…`: by that member's word alone
    /// the hold ends then
    #[arg(long = "for", value_name = "MEMBER OR MESSAGE")]
    finding_of: Option<Finding>,
}

impl Command for HoldArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Hold)
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let HoldArgs {
            url,
            reason,
            finding,
            finding_of,
        } = self;
        let finding = finding_of.or(finding.then_some(Finding::Own));
        let whose = match finding {
            Some(Finding::Of(_) | Finding::In(_)) => "the member whose finding it is",
            Some(Finding::Own) | None => "you",
        };
        let hold = HoldPr {
            pr: url,
            reason,
            finding,
        };
        ask::<HoldRoute>(ctx.company.daemon()?, &hold, ANSWER)?;
        let pr = &hold.pr;
        ctx.out.print(format_args!(
            "held {pr}, at every head, until {whose} or the {} lets it go: co pr unhold {pr}\n",
            called(MANAGER)
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}
