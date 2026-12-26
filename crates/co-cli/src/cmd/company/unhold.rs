//! `co pr unhold`: a held pull request let go.

use std::process::ExitCode;

use clap::Args;
use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal};
use co_messages::queue::{QueueCheck, UnholdRoute};

use crate::about::About;
use crate::cmd::msg::{ANSWER, Print};
use crate::{Checked, Command, Context};

/// Let a PR go that you hold; the manager ends every hold on it.
#[derive(Debug, Args)]
pub struct UnholdArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
}

impl Command for UnholdArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        for hold in ask::<UnholdRoute>(ctx.company.daemon()?, &self.url, ANSWER)? {
            ctx.out.print(format_args!("let go: {hold}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
