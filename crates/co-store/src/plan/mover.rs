//! Whose move an open request waits for.

use std::fmt;

use crate::{
    order::Subtask,
    task::{
        TellsTurns,
        Turn,
    },
};
use co_core::{
    At,
    Group,
    PullRequestRef,
};
use serde::{
    Deserialize,
    Serialize,
};

/// Who clears one thing that keeps a request from its merge. The judge of the merge says it of each, and the
/// [`first`](Mover::first) of them has the next move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mover {
    /// Its author, who does this.
    Author(Does),
    /// Its reviewers, of each of these groups; any reviewer, where none is named.
    Reviewers(Vec<Group>),
    /// The team lead, who decides a round of reviews.
    Lead,
    /// Whoever holds it.
    Holder,
    /// Whoever merges it by hand.
    Merger,
    /// A manager, who merges it.
    Manager,
    /// The owner, who merges it.
    Owner,
    /// Nobody: this comes by itself.
    Nobody(Comes),
}

/// What an author does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Does {
    /// Finishes the draft.
    Finish,
    /// Takes the branch in that it goes into.
    Solve,
    /// Mends what a check found.
    Mend,
    /// Makes the changes that a reviewer asks for.
    Answer,
    /// Reviews it, before anybody else does.
    Review,
    /// Clears what else is in its way.
    Clear,
    /// Hands it in at its newest commit.
    HandIn,
}

/// What comes by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Comes {
    /// The end of the owner's stop.
    Lift,
    /// The end of its checks.
    Checks,
    /// The look of the lints.
    Lints,
    /// GitHub's word whether it merges.
    GitHub,
    /// The merge of another request.
    Other(PullRequestRef),
    /// The owner's answer to a question that was put to them.
    Answer,
    /// A run that passes on the branch it goes into.
    Base,
    /// Its merge, which nothing keeps back.
    Merge,
}

/// One thing that keeps a request from its merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lack {
    /// Who clears it.
    pub mover: Mover,
    /// What it is, in words.
    pub why: String,
    /// The part of `why` that stays the same as long as it is the same lack: which checks still run is no part of a
    /// failed one.
    pub fault: String,
    /// Whether a merge by hand waits for it that neither the owner's list nor an offer to the managers tells of.
    pub unoffered: bool,
    /// Whether it is an approve: of the groups that `mover` names, or of any reviewer where that names none.
    pub approve: bool,
    /// How many answers of its author wait for the judgement of those groups, where that is all that lacks of the approve.
    pub answers: usize,
}

/// A request that holds rows of other members beside its author's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joint {
    /// The author's own row in it.
    pub own: Subtask,
    /// Whether nothing of those others keeps its author from handing it in: each said how to see their row live.
    pub filled: bool,
}

/// Whose move a request was found to wait for last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastMover {
    /// Who.
    pub mover: Mover,
    /// Whether something of the request changed since, so that it may be another's by now.
    pub old: bool,
}

impl fmt::Display for LastMover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.mover.step())?;
        if self.old {
            f.write_str(" (something changed since, so it is looked at anew)")?;
        }
        Ok(())
    }
}

/// Tells whose move an open request waits for.
pub trait Movers: Send + Sync {
    /// Whose move `pr` was found to wait for last; none where nobody looked yet.
    fn mover(&self, pr: &PullRequestRef) -> Option<LastMover>;

    /// The same, but none where something changed since: it is judged again, and the log goes first until then.
    fn current(&self, pr: &PullRequestRef) -> Option<Mover> {
        let last = self.mover(pr).filter(|last| !last.old)?;
        Some(last.mover)
    }

    /// Whose move `pr`, an open request, waits for at `now`: as it was judged, else as `turn`, its thread, tells; none
    /// where the thread tells that every review is in, and nothing more is known.
    fn of(&self, pr: &PullRequestRef, turn: &Turn, now: At) -> Option<Mover> {
        self.current(pr).or_else(|| turn.mover(now))
    }
}

/// Judges no request: its thread alone tells whose move it is.
pub struct Unjudged;

impl Movers for Unjudged {
    fn mover(&self, _: &PullRequestRef) -> Option<LastMover> {
        None
    }
}

/// What tells whose move the open requests wait for.
#[derive(Clone, Copy)]
pub struct Judged<'j> {
    /// How each was judged.
    pub movers: &'j dyn Movers,
    /// Which verdicts of earlier commits count in its thread, and which reviews it needs.
    pub carried: &'j dyn TellsTurns,
    /// The time.
    pub now: At,
}

impl fmt::Display for Does {
    /// What is to do, as its author is told.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Does::Finish => "finish the draft",
            Does::Solve => "take in the branch it goes into, with which it conflicts",
            Does::Mend => "mend the check that failed",
            Does::Answer => "make the changes that are asked for",
            Does::Review => "review it yourself first",
            Does::Clear => "clear what is in its way",
            Does::HandIn => "hand it in",
        })
    }
}

impl fmt::Display for Comes {
    /// What the request does meanwhile.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Comes::Lift => "goes on once the owner lifts the stop",
            Comes::Checks => "waits for its checks",
            Comes::Lints => "waits for the lints",
            Comes::GitHub => "waits for GitHub to say whether it merges",
            Comes::Other(pr) => return write!(f, "waits for the merge of {pr}"),
            Comes::Answer => "waits for the owner's answer",
            Comes::Base => "waits for a run that passes on the branch it goes into",
            Comes::Merge => "merges by itself",
        })
    }
}

impl Mover {
    /// Who of `all` has the next move. It merges where nothing is left.
    pub fn first(all: impl IntoIterator<Item = Mover>) -> Mover {
        let first = all.into_iter().min_by_key(Mover::rank);
        first.unwrap_or(Mover::Nobody(Comes::Merge))
    }

    /// What a request waits for by `mover`; its merge, where nothing more is known than that every review is in.
    pub fn told(mover: Option<&Mover>) -> String {
        mover.map_or_else(
            || "its merge, as every review is in".to_owned(),
            Mover::step,
        )
    }

    /// Whether a review is to be given: a reviewer's, or the team lead's, who decides a round.
    pub fn reviews(&self) -> bool {
        matches!(self, Mover::Reviewers(_) | Mover::Lead)
    }

    /// Whose move it is and what they do, in words.
    pub fn step(&self) -> String {
        match self {
            Mover::Author(does) => format!("its author: {does}"),
            Mover::Reviewers(groups) if groups.is_empty() => {
                "a reviewer: a verdict on it".to_owned()
            }
            Mover::Reviewers(groups) => {
                format!("{}: a verdict on it", Turn::positions(groups))
            }
            Mover::Lead => "the team lead: decide the round of reviews".to_owned(),
            Mover::Holder => "whoever holds it: let it go".to_owned(),
            Mover::Merger => {
                "whoever merges it: read it, then merge it by hand".to_owned()
            }
            Mover::Manager => "a manager: merge it".to_owned(),
            Mover::Owner => "the owner: merge it".to_owned(),
            Mover::Nobody(comes) => format!("nobody: it {comes}"),
        }
    }

    /// What needs a new commit goes first, since that starts the checks and the reviews again; then the reviews, whose
    /// findings may need one; then what keeps back the merge alone, and at last who merges: the owner where one thing makes
    /// it theirs, whoever else might by another.
    fn rank(&self) -> u8 {
        match self {
            Mover::Nobody(Comes::Lift) => 0,
            Mover::Author(Does::Finish) => 1,
            Mover::Author(Does::Solve) => 2,
            Mover::Author(Does::Mend) => 3,
            Mover::Author(Does::Answer) => 4,
            Mover::Author(Does::Clear) => 5,
            Mover::Author(Does::Review) => 6,
            Mover::Lead => 7,
            Mover::Reviewers(_) => 8,
            Mover::Author(Does::HandIn) => 9,
            Mover::Holder => 10,
            Mover::Nobody(Comes::Checks | Comes::Lints | Comes::GitHub) => 11,
            Mover::Nobody(Comes::Other(_) | Comes::Answer) => 12,
            Mover::Nobody(Comes::Base) => 13,
            Mover::Owner => 14,
            Mover::Manager => 15,
            Mover::Merger => 16,
            Mover::Nobody(Comes::Merge) => 17,
        }
    }
}

impl fmt::Display for Mover {
    /// How the one thing is cleared.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Mover::Author(_) => "its author clears it",
            Mover::Reviewers(_) => "a reviewer clears it",
            Mover::Lead => "the team lead decides the round",
            Mover::Holder => "whose word ends the hold lets it go",
            Mover::Merger => "it merges by hand",
            Mover::Manager => "a manager merges it",
            Mover::Owner => "the owner merges it",
            Mover::Nobody(Comes::Base) => "a run that passes there clears it",
            Mover::Nobody(Comes::Answer) => "the owner's answer clears it",
            Mover::Nobody(_) => "it passes",
        })
    }
}
