//! What a row still lacks of the word on the owner's orders behind it, before its work may begin.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    DecisionId,
    DifferenceId,
    company::OWNER,
};

use super::Plan;
use crate::{
    difference::{
        DifferenceState,
        DifferenceStates,
    },
    order::Subtask,
};

/// One thing that keeps a row from its work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordLack {
    /// The order has a sentence without a place.
    Place(DecisionId),
    /// Nobody said what the row, as its text is now, does otherwise than the order.
    Word(DecisionId),
    /// The owner did not agree to this difference, which stands on the row; without a state where nobody told how it
    /// stands.
    Difference(DifferenceId, Option<DifferenceState>),
}

impl WordLack {
    /// Whether it is a difference that the owner did not agree to, which holds a row in work too.
    pub fn is_difference(&self) -> bool {
        matches!(self, WordLack::Difference(..))
    }

    /// Whether the owner's answer alone ends it.
    pub fn is_the_owners(&self) -> bool {
        matches!(self, WordLack::Difference(_, Some(DifferenceState::Waits)))
    }

    /// It in words, for `row`, with the command that ends it where there is one.
    pub fn told<'l>(&'l self, row: &'l Subtask) -> WordLackTold<'l> {
        WordLackTold { lack: self, row }
    }
}

/// A [`WordLack`] of a row, in words.
pub struct WordLackTold<'l> {
    lack: &'l WordLack,
    row: &'l Subtask,
}

impl fmt::Display for WordLackTold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let WordLackTold { lack, row } = self;
        match lack {
            WordLack::Place(order) => write!(
                f,
                "a sentence of {order} has no place: `co decision word {order}` with `--settled`, `--no-wish` or `--not-built` \
                 gives it one"
            ),
            WordLack::Word(order) => write!(
                f,
                "nobody said what it does otherwise than {order}: `co decision word {order} --row {row} --otherwise nothing`, or \
                 each difference in the place of `nothing`"
            ),
            WordLack::Difference(id, state) => {
                let order = id.order;
                match state {
                    None => write!(f, "how {id} stands with {OWNER} is not known"),
                    Some(DifferenceState::NotAsked) => write!(
                        f,
                        "{OWNER} is not asked about {id} yet: `co decision word {order}` asks"
                    ),
                    Some(DifferenceState::Waits) => {
                        write!(f, "{id} waits for {OWNER}'s answer")
                    }
                    Some(DifferenceState::Refused) => write!(
                        f,
                        "{OWNER} did not agree to {id}: `co decision word {order} --row {row} --drop d{}` once the row is to be \
                         built as {OWNER} said",
                        id.number
                    ),
                    Some(DifferenceState::Agreed) => write!(f, "{OWNER} agreed to {id}"),
                }
            }
        }
    }
}

/// Who knows what each row lacks of the word on the owner's orders.
pub trait OrderWord {
    /// What each open row of `plan`, the plan of `task`, lacks, by the row's id, where the differences stand as `states`
    /// tells; a row that lacks nothing is left out.
    fn lacks(
        &self,
        task: &str,
        plan: &Plan,
        states: Option<&DifferenceStates>,
    ) -> BTreeMap<String, Vec<WordLack>>;
}
