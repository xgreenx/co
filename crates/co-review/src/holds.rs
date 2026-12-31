//! The holds members set on pull requests, as the judge of a merge asks for them.

use std::fmt;

use co_core::{
    ChangeName,
    MANAGER,
    PullRequestRef,
    Refusal,
    Sha,
    TaskId,
    UnreadFiles,
};
use co_ledger::stages::Stages;
use co_lints::Gap;
use co_messages::queue::HeldPr;
use co_store::{
    called::called,
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Roster,
        TellsConversation,
    },
};

use crate::at_rest::EachMoves;

/// Who tells the holds that stand.
pub trait Holds {
    /// The holds on `pr`. An error where nobody tells them, and then nothing merges.
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal>;

    /// Whether a hold may stand on any pull request: no is sure, yes is not.
    fn may_be(&self) -> bool {
        true
    }
}

/// Who tells what the lints keep from its merge.
pub trait HeadLints {
    /// Why `change` does not merge at `head` by what they say of it, where `passed` are the files let pass; none where they keep
    /// nothing. An error where nobody tells.
    fn stops(
        &self,
        change: &ChangeName,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal>;
}

/// Who tells how far the open rows are, which says whether their members have something to write.
pub trait TellsStages {
    /// Those of every open task; none where nobody tells them, and then the tasks' logs alone say who is at work.
    fn stages(&self) -> Option<Stages>;
}

/// Who tells what moves the members' rows on beside their own work, which says who is free for another one.
pub trait TellsMoves {
    /// That of every standing member; empty where nobody tells it, and then a row that waits for an answer or a run keeps its
    /// member at work.
    fn moves(&self) -> EachMoves;
}

/// The holds, the lints, the questions, the stages, the moves and the conversation of a company that judges no merge and closes no task: it tells none, so nothing
/// merges through it and each task stays open.
#[derive(Clone, Copy, Debug)]
pub struct Untold;

impl Holds for Untold {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        Err(Refusal::new(format!(
            "whether {pr} is held is not known here."
        )))
    }
}

impl HeadLints for Untold {
    fn stops(
        &self,
        change: &ChangeName,
        _: &Sha,
        _: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        Err(Refusal::new(format!(
            "whether the lints read {change} is not known here."
        )))
    }
}

impl TellsQuestions for Untold {
    fn of(&self, _: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        Err(Refusal::new(
            "the open questions of a task are not known here.",
        ))
    }
}

impl TellsStages for Untold {
    fn stages(&self) -> Option<Stages> {
        None
    }
}

impl TellsConversation for Untold {
    fn conversation(&self, _: &Roster) -> Option<String> {
        None
    }
}

impl TellsMoves for Untold {
    fn moves(&self) -> EachMoves {
        EachMoves::default()
    }
}

/// A hold as whoever merges, or asks where a PR stands, reads it, with who ends it.
pub(crate) struct Held<'h>(pub(crate) &'h HeldPr);

impl fmt::Display for Held<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Held(hold) = self;
        let (pr, speaks) = (&hold.pr, hold.speaks());
        write!(
            f,
            "{hold} ({speaks} or the {} ends it: co pr unhold {pr})",
            called(MANAGER)
        )
    }
}
