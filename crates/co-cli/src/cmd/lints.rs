//! What the daemon's lint says of a member's pull request, and the process in which it reads the files.

use std::io;
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_core::Refusal;
use co_core::daemon::ask;
use co_github::github::pull_request::PullRequest;
use co_lints::Sides;
use co_watch::lints::{LintAsk, LintRoute, Linted};

use crate::{Checked, Command, Company, Context, QueueCheck};

/// How long the daemon may take: it may have to fetch the repository first.
const JUDGED: Duration = Duration::from_secs(60);

impl Company<'_> {
    /// What the lint says of `pr`; none where it says nothing, or doesn't read it.
    pub(crate) fn linted(&self, pr: &PullRequest) -> Result<Option<Linted>, Refusal> {
        match LintAsk::of(pr) {
            Some(change) => Ok(ask::<LintRoute>(self.daemon()?, &change, JUDGED)?),
            None => Ok(None),
        }
    }
}

/// `co free-functions`: what the daemon starts to have the files of a change parsed.
#[derive(Debug, Args)]
pub struct FreeFunctionsArgs {}

impl FreeFunctionsArgs {
    /// The command below `co`.
    pub(crate) const NAME: &'static str = "free-functions";
}

impl Command for FreeFunctionsArgs {
    /// It reads its standard input alone, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        Sides::answer(io::stdin().lock(), &mut ctx.out)
            .map_err(|e| Refusal::new(format!("co {}: {e}", FreeFunctionsArgs::NAME)))?;
        Ok(ExitCode::SUCCESS)
    }
}
