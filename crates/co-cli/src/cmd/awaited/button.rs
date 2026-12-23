//! The button of an item on the owner's list: what a manager names of it, the act GitHub gives for that, and how it stands
//! now.

use std::fmt;

use clap::{Args, ValueEnum};
use co_core::{PullRequestRef, Refusal, RunRef};
use co_messages::awaited::Link;
use co_messages::button::Act;
use co_messages::button::fixed::{Fixed, Look};
use co_review::company::{Company, CompanyError};

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Does {
    /// Merges the item's pull request, by the method the company asks for in its repository.
    Merge,
    /// Approves it in the owner's name, then merges it.
    ApproveAndMerge,
    /// Approves it in the owner's name.
    Approve,
    /// Lets the item's run go on, which waits for an approval.
    ApproveRun,
    /// Runs it once more.
    Rerun,
}

/// The button an item gets.
#[derive(Debug, Default, Args)]
pub struct ButtonArgs {
    /// What a press on the item's button does. The commit, the branch and all else of it are read from GitHub now: after
    /// a later push nothing starts, until you give the button anew.
    #[arg(long, value_enum)]
    pub button: Option<Does>,
    /// With `--button approve-run`: the environment to approve, where the run waits for several.
    #[arg(long, requires = "button")]
    pub environment: Option<String>,
}

/// An act as a manager names it, whose rest GitHub knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// A merge.
    Merge {
        /// The pull request.
        pr: PullRequestRef,
        /// Whether the owner's approval goes first.
        approves: bool,
    },
    /// An approval of a pull request.
    Approve(PullRequestRef),
    /// The approval of a run that waits.
    ApproveRun {
        /// The run.
        run: RunRef,
        /// The environment, where it was named.
        environment: Option<String>,
    },
    /// Another attempt of a run.
    Rerun(RunRef),
}

impl ButtonArgs {
    /// The act named for an item about `link`; none where no button is.
    pub fn wanted(self, link: Option<&Link>) -> Result<Option<Wanted>, Refusal> {
        let ButtonArgs { button, environment } = self;
        let Some(does) = button else {
            return Ok(None);
        };
        if environment.is_some() && does != Does::ApproveRun {
            return Err(Refusal::new("--environment goes with `--button approve-run` alone."));
        }
        let wanted = match (does, link.cloned()) {
            (Does::Merge, Some(Link::PullRequest(pr))) => Wanted::Merge { pr, approves: false },
            (Does::ApproveAndMerge, Some(Link::PullRequest(pr))) => Wanted::Merge { pr, approves: true },
            (Does::Approve, Some(Link::PullRequest(pr))) => Wanted::Approve(pr),
            (Does::ApproveRun, Some(Link::Run(run))) => Wanted::ApproveRun { run, environment },
            (Does::Rerun, Some(Link::Run(run))) => Wanted::Rerun(run),
            (Does::Merge | Does::ApproveAndMerge | Does::Approve, _) => {
                return Err(Refusal::new(
                    "this button is about a pull request, and the item is about none: add it with `--pr <link>`.",
                ));
            }
            (Does::ApproveRun | Does::Rerun, _) => {
                return Err(Refusal::new(
                    "this button is about a workflow run, and the item is about none: add it with `--run <link>`.",
                ));
            }
        };
        Ok(Some(wanted))
    }
}

/// Reads acts from GitHub.
pub trait Acts {
    /// `wanted` with all that GitHub knows of it now.
    fn act(&self, wanted: &Wanted) -> Result<Act, Refusal>;

    /// `act` as the owner reads it before a press.
    fn look(&self, act: &Act) -> Result<Look, Refusal>;
}

impl Acts for crate::Company<'_> {
    fn act(&self, wanted: &Wanted) -> Result<Act, Refusal> {
        let github = self.github()?;
        let config = &self.gated()?;
        let mut co = Company {
            config,
            ..self.acting(self.reader()?)?
        };
        let buttons = &self.build().buttons()?;
        let fixed = Fixed {
            github: &github,
            buttons,
        };
        let act = match wanted {
            Wanted::Merge { pr, approves } => co.merge_of(&github, pr, *approves),
            Wanted::Approve(pr) => co.approval_of(&github, pr),
            Wanted::ApproveRun { run, environment } => fixed
                .approval_of(run, environment.as_deref())
                .map_err(CompanyError::from),
            Wanted::Rerun(run) => fixed.rerun_of(run).map_err(CompanyError::from),
        };
        Ok(act?)
    }

    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        let github = self.github()?;
        let config = &self.gated()?;
        let mut co = Company {
            config,
            ..self.acting(self.reader()?)?
        };
        Ok(co.look_at(&github, self.carry(&github)?, &self.build().buttons()?, act)?)
    }
}

/// How an item's button stands now, each line with its newline; nothing for an item without one.
pub(super) struct Now(Option<Result<Look, Refusal>>);

impl Now {
    /// `button` as `acts` reads it now.
    pub(super) fn of(acts: &impl Acts, button: Option<&Act>) -> Now {
        Now(button.map(|act| acts.look(act)))
    }
}

impl fmt::Display for Now {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = match &self.0 {
            None => return Ok(()),
            Some(Err(unread)) => return writeln!(f, "button: how it stands now was not read: {unread}"),
            Some(Ok(Look::Stopped(why))) => {
                return why.iter().try_for_each(|why| writeln!(f, "button, closed now: {why}"));
            }
            Some(Ok(Look::Ready(shown))) => shown,
        };
        writeln!(f, "button: {}", shown.words)?;
        for part in &shown.facts {
            writeln!(f, "  {}: {}", part.name, part.text)?;
        }
        for note in &shown.notes {
            writeln!(f, "  to read: {note}")?;
        }
        shown
            .again
            .iter()
            .try_for_each(|again| writeln!(f, "  asked once more: {again}"))
    }
}
