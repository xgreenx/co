//! `co self-merge`: which merge lines merge by themselves.

use std::fmt;
use std::process::ExitCode;

use clap::Subcommand;
use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal};
use co_messages::messages::record::MergeLine;
use co_messages::queue::{LastMergeLinesRoute, QueueCheck};
use co_review::by_itself::{Found, MergeLines};
use co_review::company::Company;

use crate::cmd::msg::{ANSWER, Print};
use crate::{Checked, Command, Context};

/// Which merge lines merge by themselves.
#[derive(Clone, Debug, Subcommand)]
pub enum SelfMergeCommand {
    /// Tells whether a pull request would merge by itself now, and all that keeps it from it. It merges nothing.
    Try {
        /// The pull request's link.
        url: PullRequestRef,
    },
}

impl Command for SelfMergeCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            SelfMergeCommand::Try { .. } => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let SelfMergeCommand::Try { url } = self;
        let place = &ctx.company;
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "a merge line is read from the company's own messages, never beside a CO_STORE folder.",
            ));
        }
        let github = place.github()?.with_reserve();
        let config = place.gated()?;
        let mut co = Company {
            config: &config,
            carry: Box::new(place.carry(&github)?),
            ..place.acting(place.store(&checked)?)?
        };
        let found = co.by_itself(&github, &Told(place), &url)?;
        ctx.out.print(Tried { url, found })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The merge lines as the daemon tells them.
struct Told<'c, 'a>(&'c crate::Company<'a>);

impl MergeLines for Told<'_, '_> {
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal> {
        let asked = ask::<LastMergeLinesRoute>(self.0.daemon()?, pr, ANSWER);
        asked.map_err(|e| Refusal::new(format!("cannot tell the merge lines on {pr}: {e}")))
    }
}

/// What `co self-merge try` prints.
struct Tried {
    url: PullRequestRef,
    found: Found,
}

impl fmt::Display for Tried {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Tried { url, found } = self;
        let line = |f: &mut fmt::Formatter<'_>| match &found.line {
            Some(line) => writeln!(f, "{url} at {}, by {}:", line.sha, line.id),
            None => writeln!(f, "{url}:"),
        };
        line(f)?;
        if found.leaves.is_empty() {
            return writeln!(f, "it would merge by itself. Nothing was merged.");
        }
        writeln!(f, "it does not merge by itself:")?;
        for why in &found.leaves {
            writeln!(f, "- {}", why.to_string().trim_end().replace('\n', "\n  "))?;
        }
        Ok(())
    }
}
