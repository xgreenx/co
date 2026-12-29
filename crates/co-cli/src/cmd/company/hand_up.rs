//! `co pr hand-up`: a manager has the owner decide on the merge of a pull request.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    PullRequestRef,
    Refusal,
    company::OWNER,
};
use co_messages::queue::QueueCheck;
use co_review::look::OneLine;

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Have the owner decide on a PR's merge, with the reason (manager). It holds at each later commit, and the owner's list
/// shows the merge once nothing else is missing
#[derive(Debug, Args)]
pub struct HandUpArgs {
    /// The PR.
    url: PullRequestRef,
    /// Why it needs the owner, in one line.
    #[arg(required_unless_present = "back")]
    why: Option<OneLine>,
    /// Take it back: whoever merges by the settings merges it again.
    #[arg(long, conflicts_with = "why")]
    back: bool,
}

impl Command for HandUpArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let HandUpArgs { url, why, back } = self;
        let place = &ctx.company;
        let mut co = place.judging(place.store(&checked)?)?;
        let is_new = co.hands_up(&url, why)?;
        let stands = match back {
            true => format!("{url} merges by the settings"),
            false => format!("{OWNER} decides on the merge of {url}"),
        };
        let already = if is_new { "" } else { ", as before" };
        ctx.out.print(format_args!("{stands}{already}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
