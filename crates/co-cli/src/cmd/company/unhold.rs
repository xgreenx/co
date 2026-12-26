//! `co pr unhold`: a held pull request let go.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    PullRequestRef,
    Refusal,
    daemon::ask,
};
use co_messages::{
    messages::record::MessageId,
    queue::{
        HoldsRoute,
        QueueCheck,
        UnholdPr,
        UnholdRoute,
    },
};

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::{
        ANSWER,
        Print,
    },
};

/// Let a PR go that you hold, or that is held for your finding; the manager ends every hold on it.
#[derive(Debug, Args)]
pub struct UnholdArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The message, such as `M-…`, by which the member whose finding you hold it for lets it go: sent to you
    /// since the hold, with the link of the PR or as the answer to a message of yours with it
    #[arg(long, value_name = "MESSAGE")]
    yes: Option<MessageId>,
}

impl Command for UnholdArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let UnholdArgs { url: pr, yes } = self;
        let daemon = ctx.company.daemon()?;
        for hold in ask::<UnholdRoute>(
            daemon,
            &UnholdPr {
                pr: pr.clone(),
                yes,
            },
            ANSWER,
        )? {
            ctx.out.print(format_args!("let go: {hold}\n"))?;
        }
        for hold in ask::<HoldsRoute>(daemon, &vec![pr], ANSWER)? {
            ctx.out.print(format_args!("held still: {hold}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
