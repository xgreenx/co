//! `co pr state`: where a pull request stands.

use std::process::ExitCode;

use clap::Args;
use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal};
use co_messages::queue::QueueCheck;
use co_review::state::StateRoute;
use co_watch::calls::CallsRoute;

use crate::cmd::msg::{ANSWER, Print};
use crate::{Checked, Command, Context};

/// Where a PR stands, in one short block: state, head, base, whether it merges now, checks, each reviewer's last
/// verdict and the head it judged, and what people of the repo wrote since the last push.
#[derive(Debug, Args)]
pub struct StateArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
}

impl Command for StateArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let StateArgs { url } = self;
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        // Without the daemon, or where it does not keep all of it, GitHub tells.
        let kept = place
            .daemon()
            .and_then(|daemon| Ok(ask::<StateRoute>(daemon, &url, ANSWER)?));
        match kept {
            Ok(Some(kept)) => ctx.out.print(kept)?,
            Ok(None) | Err(_) => {
                let mut co = place.reviewing(&github)?;
                ctx.out.print(co.stands(&github, &url)?)?;
            }
        }
        // Without the daemon nobody is called.
        let seats = place
            .daemon()
            .and_then(|daemon| Ok(ask::<CallsRoute>(daemon, &url, ANSWER)?));
        for seat in seats.unwrap_or_default() {
            ctx.out.print(format_args!("{seat}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
