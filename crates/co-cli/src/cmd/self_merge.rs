//! `co self-merge`: which merge lines merge by themselves.

use std::fmt;
use std::process::ExitCode;

use clap::Subcommand;
use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal};
use co_github::Seen;
use co_messages::messages::record::MergeLine;
use co_messages::messages::self_merges::StartedMerge;
use co_messages::queue::{
    LastMergeLinesRoute, QueueCheck, SelfMerge, SelfMergeRoute, SelfMergeSwitch, SelfMergeSwitchRoute, SelfMergesRoute,
    Stop,
};
use co_review::by_itself::{Found, MergeLines};
use co_review::company::Company;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::cmd::msg::{ANSWER, Print};
use crate::main_head::MainHead;
use crate::{Checked, Command, Context};

/// Which merge lines merge by themselves.
#[derive(Clone, Debug, Subcommand)]
pub enum SelfMergeCommand {
    /// Lets complete merge lines merge by themselves, those of the repositories in `[gate.merge.self]`: a manager's.
    On,
    /// Ends that at once: any member's.
    Off,
    /// Tells whether a pull request would merge by itself now, and all that keeps it from it. It merges nothing.
    Try {
        /// The pull request's link.
        url: PullRequestRef,
    },
    /// Lists what the daemon merged by itself, by UTC day: the last days', where no day is named.
    List {
        /// From this UTC day on, as `2026-12-15`.
        #[arg(long)]
        since: Option<Date>,
    },
}

impl Command for SelfMergeCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            SelfMergeCommand::On => QueueCheck::Forward,
            SelfMergeCommand::Off => QueueCheck::Stop(Stop::Hold),
            SelfMergeCommand::Try { .. } | SelfMergeCommand::List { .. } => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "merge lines and their switch are in the company's own messages, never beside a CO_STORE folder.",
            ));
        }
        let switch = match self {
            SelfMergeCommand::On => SelfMergeSwitch::On,
            SelfMergeCommand::Off => SelfMergeSwitch::Off,
            SelfMergeCommand::Try { url } => return Self::tries(url, ctx, checked),
            SelfMergeCommand::List { since } => {
                let merges = ask::<SelfMergesRoute>(place.daemon()?, &since, ANSWER)?;
                ctx.out.print(Listed(merges))?;
                return Ok(ExitCode::SUCCESS);
            }
        };
        let stands = ask::<SelfMergeSwitchRoute>(place.daemon()?, &switch, ANSWER)?;
        ctx.out.print(Stands(stands))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl SelfMergeCommand {
    /// Runs `co self-merge try`.
    fn tries(url: PullRequestRef, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        let checkout = place.main_checkout()?;
        let main = MainHead::of(place.env(), &checkout);
        let head = main.newest()?;
        let config = main.gated_at(&head, place.config()?)?;
        let mains = main.mains(&head)?;
        let mut co = Company {
            config: &config,
            carry: Box::new(place.carry(&github)?),
            ..place.acting(place.store(&checked)?)?
        };
        let found = co.by_itself(&github, &Told(place), &mains, &url)?;
        let stands = ask::<SelfMergeRoute>(place.daemon()?, &(), ANSWER)?;
        ctx.out.print(Tried { url, found })?;
        ctx.out.print(Stands(stands))?;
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

/// The line that tells how the switch stands.
struct Stands(SelfMerge);

impl fmt::Display for Stands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "merging by itself is {}", self.0)
    }
}

/// What `co self-merge list` prints.
struct Listed(Vec<StartedMerge>);

impl fmt::Display for Listed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return writeln!(f, "nothing merged by itself");
        }
        let day = |merge: &StartedMerge| Timestamp::from(merge.start.at).to_zoned(TimeZone::UTC).date();
        for merges in self.0.chunk_by(|a, b| day(a) == day(b)) {
            writeln!(f, "{}", day(&merges[0]))?;
            for merge in merges {
                merge.fmt_line(f)?;
            }
        }
        Ok(())
    }
}

/// A started merge as its line of the list.
trait Line {
    /// The request, its head, the commit, whose account and whose approves counted, or why it did not merge.
    fn fmt_line(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

impl Line for StartedMerge {
    fn fmt_line(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StartedMerge { start, ended, commit } = self;
        if let Some(pr) = start.pr() {
            write!(f, "- {pr} at {}", start.act.head())?;
        }
        match ended.as_ref().map(|ended| &ended.seen) {
            Some(Seen::Done { by, .. }) => {
                f.write_str(": merged")?;
                if let Some(commit) = commit {
                    write!(f, " as {commit}")?;
                }
                if let Some(by) = by {
                    write!(f, " by {by}")?;
                }
            }
            Some(Seen::NotDone { why }) => write!(f, ": not merged: {}", why.trim_end().replace('\n', "\n  "))?,
            Some(Seen::Unknown { why, .. }) => {
                write!(f, ": nobody can tell: {}", why.trim_end().replace('\n', "\n  "))?
            }
            Some(Seen::Runs { .. }) | None => f.write_str(": started, and its end is not read yet")?,
        }
        writeln!(f, "; approved by {}", start.approved.join(", "))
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
