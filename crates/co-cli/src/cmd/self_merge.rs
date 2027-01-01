//! `co self-merge`: which merge lines merge by themselves, and which a person merges.

use std::{
    fmt,
    process::ExitCode,
    time::Duration,
};

use clap::Subcommand;
use co_core::{
    DecisionId,
    PullRequestRef,
    Refusal,
    company::REPOSITORY,
    daemon::ask,
};
use co_github::{
    Lent,
    MainRow,
};
use co_messages::{
    messages::{
        record::MergeLine,
        self_merges::StartedMerge,
    },
    queue::{
        LastMergeLinesRoute,
        MergeLook,
        MergeLookRoute,
        QueueCheck,
        SelfMerge,
        SelfMergeRoute,
        SelfMergeSwitch,
        SelfMergeSwitchRoute,
        SelfMergesRoute,
        StandingLinesRoute,
        Stop,
    },
};
use co_review::{
    by_itself::{
        Found,
        Hand,
        Judging,
        MergeLines,
    },
    company::{
        Company,
        CompanyError,
    },
};
use co_store::task::Tasks as _;
use co_watch::mergelooks::Awaits;
use jiff::civil::Date;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        msg::{
            ANSWER,
            Print,
        },
        settings::{
            head::HeadCheck,
            staff::OfPlace,
        },
    },
    main_head::MainHead,
};

/// How long a first judgement of a request may take.
const JUDGED: Duration = Duration::from_secs(60);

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
            SelfMergeCommand::Try { .. }
            | SelfMergeCommand::Hand
            | SelfMergeCommand::List { .. } => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let of_company = !matches!(self, SelfMergeCommand::Try { .. });
        if of_company && place.copy_folder().is_some() {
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
        let look = ask::<MergeLookRoute>(place.daemon()?, &url, JUDGED)?;
        let stands = ask::<SelfMergeRoute>(place.daemon()?, &(), ANSWER)?;
        ctx.out.print(Looked(look))?;
        ctx.out.print(Stands(stands))?;
        Ok(ExitCode::SUCCESS)
    }

    /// Runs `co self-merge hand`: each request once, by the line the judge reads. A request that cannot be judged
    /// stands among the others, with why, by its oldest standing line.
    fn hands(ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let mut lines = ask::<StandingLinesRoute>(place.daemon()?, &(), ANSWER)?;
        lines.sort_by_key(|line| line.id);
        let mut prs: Vec<PullRequestRef> = Vec::new();
        for line in &lines {
            if !prs.contains(&line.pr) {
                prs.push(line.pr.clone());
            }
        }
        let Judged { mains, found } = Judged::of(place, &prs)?;
        let mut hands = Hands::default();
        for (pr, found) in prs.iter().zip(found) {
            let found = match found {
                Ok(found) => found,
                Err(error) => {
                    if let Some(line) = lines.iter().find(|line| line.pr == *pr) {
                        hands
                            .missing
                            .push((line.clone(), format!("it can't be judged: {error}")));
                    }
                    continue;
                }
            };
            let (Some(hand), Some(line)) = (found.by_hand(&mains), found.line) else {
                continue;
            };
            match hand {
                Hand::Ready(why) => hands.ready.push((line, why.join("; "))),
                Hand::Read(why) => hands.read.push((line, why.join("; "))),
                Hand::Decided(id, why) => {
                    hands.decided.push((line, why.join("; "), id));
                }
                Hand::Missing(why) => hands.missing.push((line, why)),
            }
        }
        ctx.out.print(hands)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Requests judged by the rules of the newest commit of the main branch.
struct Judged {
    /// The `[[main]]` rows there.
    mains: Vec<MainRow>,
    /// What keeps each request from merging by itself, in the order asked; a read that fails for one leaves the others
    /// judged.
    found: Vec<Result<Found, CompanyError>>,
}

impl Judged {
    /// Judges each of `prs`.
    fn of(place: &crate::Company<'_>, prs: &[PullRequestRef]) -> Result<Judged, Refusal> {
        let github = place.owners_github()?.with_reserve();
        let checkout = place.main_checkout()?;
        let main = MainHead::of(place.env(), &checkout);
        let head = main.newest()?;
        let config = main.gated_at(&head, place.config()?)?;
        let mains = main.mains(&head)?;
        let mut co = Company {
            config: &config,
            carry: Box::new(place.carry()?.map(Lent::anew)),
            ..place.looking()?
        };
        let files = HeadCheck {
            repository: &REPOSITORY,
            checkout: &checkout,
            home: place.home()?,
            env: place.env(),
            staff: &OfPlace(place),
        };
        let ahead = co.ahead(&github, prs);
        let tasks = co.store.tasks()?;
        let mut found = Vec::new();
        for pr in prs {
            let task = tasks.task_of(&pr.into());
            let by = Judging {
                lines: &Told(place),
                mains: &mains,
                files: &files,
                ahead: &ahead,
                own: main.brings(
                    &head,
                    task.and_then(|task| task.prs.get(pr)).map(String::as_str),
                )?,
            };
            found.push(co.tried(&github, &by, pr));
        }
        Ok(Judged { mains, found })
    }
}

/// What `co self-merge hand` prints: each line with why it is left to a person, or what is missing first.
#[derive(Default)]
pub struct Hands {
    /// The lines only a person's merge is missing for, each with why it is left to one.
    pub ready: Vec<(MergeLine, String)>,
    /// The lines only a person's merge is missing for once they read what stops it, each with why.
    pub read: Vec<(MergeLine, String)>,
    /// The lines only a manager's merge by a decision of the owner is missing for, each with why and the decision.
    pub decided: Vec<(MergeLine, String, DecisionId)>,
    /// The lines something else is missing for first, each with what.
    pub missing: Vec<(MergeLine, String)>,
}

impl fmt::Display for Hands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ready.is_empty()
            && self.read.is_empty()
            && self.decided.is_empty()
            && self.missing.is_empty()
        {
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
            let ids: Vec<String> = self
                .ready
                .iter()
                .map(|(line, _)| line.id.to_string())
                .collect();
            writeln!(f, "co pr merge --re {}", ids.join(" "))?;
        }
        if !self.read.is_empty() {
            writeln!(
                f,
                "Read first, each in a call of its own, then again with --read and the moment it prints:"
            )?;
            each(f, &self.read)?;
            self.read
                .iter()
                .try_for_each(|(line, _)| writeln!(f, "co pr merge --re {}", line.id))?;
        }
        if !self.decided.is_empty() {
            writeln!(
                f,
                "Only a manager's merge by the owner's decision is missing:"
            )?;
            for (line, why, id) in &self.decided {
                writeln!(f, "- {} at {}, by {}: {why}", line.pr, line.sha, line.id)?;
                writeln!(f, "co pr merge --re {} --decision {id}", line.id)?;
            }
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
        asked.map_err(|e| {
            Refusal::new(format!("cannot tell the merge lines on {pr}: {e}"))
        })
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
struct Looked(MergeLook);

impl fmt::Display for Looked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Looked(MergeLook {
            text,
            at,
            old,
            failed,
            ..
        }) = self;
        write!(f, "{}\njudged at {at}", text.trim_end())?;
        if *old {
            f.write_str(
                "; something changed since, or that was long ago: it is judged anew now, so ask again in some seconds",
            )?;
        }
        if let Some(why) = failed {
            write!(f, ". The last try to judge it anew failed: {why}")?;
        }
        writeln!(f)
    }
}

/// What was found of a request, in words.
pub(crate) struct Tried<'f> {
    pub(crate) url: &'f PullRequestRef,
    pub(crate) found: &'f Found,
}

impl Tried<'_> {
    /// The same, as it is kept for whoever asks.
    pub(crate) fn awaits(&self) -> Awaits {
        Awaits {
            text: self.to_string(),
            mover: self.found.mover(),
            lacks: self.found.lacks.clone(),
            head: self.found.head.clone(),
            silent: self
                .found
                .line
                .as_ref()
                .is_some_and(|line| line.by_itself.is_some()),
        }
    }
}

impl fmt::Display for Tried<'_> {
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
