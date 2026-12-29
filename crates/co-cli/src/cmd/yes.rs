//! `co yes`: the owner approves a change where one member works.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    ChangeName,
    Refusal,
    Sha,
    ShortSha as _,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_review::owners_yes::{
    OwnersYes,
    YesRoute,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        Print as _,
    },
};

/// `co yes <change> --sha <commit>`
#[derive(Debug, Args)]
pub struct YesArgs {
    /// The change's number, `C-0001`, or the link of its pull request.
    pub change: ChangeName,
    /// The commit you read, full 40 characters. A later one needs its own yes.
    #[arg(long)]
    pub sha: Sha,
}

impl Command for YesArgs {
    /// Whoever runs it is no member, whose messages could wait.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let YesArgs { change, sha } = self;
        let at = sha.short_sha().to_string();
        let merge = match &change {
            ChangeName::Number(_) => format!("co change merge {change}"),
            ChangeName::PullRequest(_) => format!("co pr merge {change} --at {sha}"),
        };
        let yes = OwnersYes { change, sha };
        ask::<YesRoute>(ctx.company.daemon()?, &yes, ANSWER)?;
        ctx.out.print(format_args!(
            "{} is approved at {at}. The member merges it: {merge}\n",
            yes.change
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}
