//! `co pr helped`: what a member did for a pull request of somebody else beside a review.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    PullRequestRef,
    Refusal,
};
use co_ledger::gripes::Minutes;
use co_messages::queue::QueueCheck;
use co_review::{
    helped::Help,
    look::OneLine,
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Tell once what you did for somebody else's PR beside a review, such as a mend with its author's yes or a merge of main.
/// It stands in the PR's thread, at `co pr state` and at its rows, and your own row's time rests for as long. A review and
/// a joined row are known already.
#[derive(Debug, Args)]
pub struct HelpedArgs {
    /// The PR.
    url: PullRequestRef,
    /// What you did, in one line, such as "merged main in".
    what: OneLine,
    /// How long it took you, such as 10m.
    #[arg(long, value_name = "TIME")]
    took: Minutes,
}

impl Command for HelpedArgs {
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
        let HelpedArgs { url, what, took } = self;
        let place = &ctx.company;
        let mut co = place.judging(place.store(&checked)?)?;
        let help = Help {
            pr: url,
            what,
            took,
        };
        let told = co.helped(&help)?;
        ctx.out
            .print(format_args!("{} helped by {}\n", help.pr, told.help))?;
        Ok(ExitCode::SUCCESS)
    }
}
