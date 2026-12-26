//! `co self-merge`: which merge lines merge by themselves, and which a person merges.

use std::fmt;
use std::process::ExitCode;

use clap::Subcommand;
use co_core::daemon::ask;
use co_core::{PullRequestRef, Refusal};
use co_messages::messages::record::MergeLine;
use co_messages::messages::self_merges::StartedMerge;
use co_messages::queue::{
    LastMergeLinesRoute, QueueCheck, SelfMerge, SelfMergeRoute, SelfMergeSwitch, SelfMergeSwitchRoute, SelfMergesRoute,
    StandingLinesRoute, Stop,
};
use co_review::by_itself::{Found, Hand, MergeLines};
use co_review::company::{Company, CompanyError};
use jiff::civil::Date;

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
    /// Tells whether a pull request would merge by itself now, and all that keeps it from it, at its head where it has no
    /// merge line. It merges nothing.
    Try {
        /// The pull request's link.
        url: PullRequestRef,
    },
    /// Lists each standing merge line that a person merges: those that only the merge is missing for, with one `co pr
    /// merge` for all of them, then the others with the one thing missing first. It merges nothing.
    Hand,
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
            SelfMergeCommand::Try { .. } | SelfMergeCommand::Hand | SelfMergeCommand::List { .. } => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "merge lines and their switch are in the company's own messages, never beside a CO_STORE folder.",
            ));
        }
        let switch = match self {
            SelfMergeCommand::On => SelfMergeSwitch::On,
            SelfMergeCommand::Off => SelfMergeSwitch::Off,
            SelfMergeCommand::Try { url } => return Self::tries(url, ctx),
            SelfMergeCommand::Hand => return Self::hands(ctx),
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
    fn tries(url: PullRequestRef, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let judged = Self::judged(place, vec![url.clone()])?.pop();
        let found = judged.ok_or_else(|| Refusal::new(format!("{url} was not judged")))?.1?;
        let stands = ask::<SelfMergeRoute>(place.daemon()?, &(), ANSWER)?;
        ctx.out.print(Tried { url, found })?;
        ctx.out.print(Stands(stands))?;
        Ok(ExitCode::SUCCESS)
    }

    /// Runs `co self-merge hand`. A line that cannot be judged stands among the others, with why.
    fn hands(ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let lines = ask::<StandingLinesRoute>(place.daemon()?, &(), ANSWER)?;
        let judged = Self::judged(place, lines.iter().map(|line| line.pr.clone()).collect())?;
        let mut hands = Hands::default();
        for (line, (_, found)) in lines.into_iter().zip(judged) {
            match found.map(|found| found.by_hand()) {
                Ok(Some(Hand::Ready(why))) => hands.ready.push((line, why.join("; "))),
                Ok(Some(Hand::Missing(why))) => hands.missing.push((line, why)),
                Ok(None) => {}
                Err(error) => hands.missing.push((line, format!("it can't be judged: {error}"))),
            }
        }
        ctx.out.print(hands)?;
        Ok(ExitCode::SUCCESS)
    }

    /// What keeps each of `prs` from merging by itself, by the rules of the newest commit of the main branch, each with
    /// its pull request; a read that fails for one leaves the others judged.
    fn judged(
        place: &crate::Company<'_>,
        prs: Vec<PullRequestRef>,
    ) -> Result<Vec<(PullRequestRef, Result<Found, CompanyError>)>, Refusal> {
        let github = place.github()?.with_reserve();
        let checkout = place.main_checkout()?;
        let main = MainHead::of(place.env(), &checkout);
        let head = main.newest()?;
        let config = main.gated_at(&head, place.config()?)?;
        let mains = main.mains(&head)?;
        let mut co = Company {
            config: &config,
            carry: Box::new(place.carry(&github)?),
            ..place.looking()?
        };
        Ok(prs
            .into_iter()
            .map(|pr| {
                let found = co.tried(&github, &Told(place), &mains, &pr);
                (pr, found)
            })
            .collect())
    }
}

/// What `co self-merge hand` prints: each line with why it is left to a person, or what is missing first.
#[derive(Default)]
struct Hands {
    ready: Vec<(MergeLine, String)>,
    missing: Vec<(MergeLine, String)>,
}

impl fmt::Display for Hands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ready.is_empty() && self.missing.is_empty() {
            return writeln!(f, "no merge line waits for a person");
        }
        let each = |f: &mut fmt::Formatter<'_>, lines: &[(MergeLine, String)]| {
            lines.iter().try_for_each(|(line, why)| {
                let why = why.trim_end().replace('\n', "\n  ");
                writeln!(f, "- {} at {}, by {}: {why}", line.pr, line.sha, line.id)
            })
        };
        if !self.ready.is_empty() {
            writeln!(f, "Only a person's merge is missing:")?;
            each(f, &self.ready)?;
            let ids: Vec<String> = self.ready.iter().map(|(line, _)| line.id.to_string()).collect();
            writeln!(f, "co pr merge {}", ids.join(" "))?;
        }
        if !self.missing.is_empty() {
            writeln!(f, "Something else is missing first:")?;
            each(f, &self.missing)?;
        }
        Ok(())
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
        for merges in self.0.chunk_by(|a, b| a.day() == b.day()) {
            writeln!(f, "{}", merges[0].day())?;
            for merge in merges {
                writeln!(f, "- {merge}")?;
            }
        }
        Ok(())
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
            let wait = found.merge.as_ref().map(|merge| merge.wait);
            return match wait.filter(|wait| wait.is_positive()) {
                Some(wait) => writeln!(
                    f,
                    "it would merge by itself, {wait:#} after its merge line and the last verdict at the earliest. Nothing was merged."
                ),
                None => writeln!(f, "it would merge by itself. Nothing was merged."),
            };
        }
        writeln!(f, "it does not merge by itself:")?;
        for why in &found.leaves {
            writeln!(f, "- {}", why.to_string().trim_end().replace('\n', "\n  "))?;
        }
        Ok(())
    }
}
