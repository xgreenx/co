//! What a row still lacks of the word on the owner's orders behind it, before its work may begin.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    DecisionId,
    DifferenceId,
    FindingId,
    company::OWNER,
};

use super::Plan;
use crate::{
    difference::{
        DifferenceStand,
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
    Difference(DifferenceId, Option<DifferenceStand>),
    /// An older decision is said to settle a sentence of the order by this difference, and does not yet or no more.
    Sentence(DifferenceId, DifferenceStand),
    /// The separate reader did not hold the row, as its text is now, against the order yet.
    Unread(DecisionId),
    /// Nobody answered what the separate reader found on the row.
    Finding(FindingId),
    /// A finding was answered without a difference of its own, and no second person confirmed that yet.
    Unseconded(FindingId),
}

impl WordLack {
    /// Whether it holds a row in work too: a difference that the owner did not agree to, and what the separate reader found while it
    /// has no answer, which may be one.
    pub fn holds_work(&self) -> bool {
        match self {
            WordLack::Difference(..) | WordLack::Finding(_) | WordLack::Unseconded(_) => {
                true
            }
            WordLack::Place(_)
            | WordLack::Word(_)
            | WordLack::Sentence(..)
            | WordLack::Unread(_) => false,
        }
    }

    /// Whether the owner's answer alone ends it.
    pub fn is_the_owners(&self) -> bool {
        let owners = DifferenceStand::Asked(DifferenceState::Waits);
        match self {
            WordLack::Difference(_, stand) => *stand == Some(owners),
            WordLack::Sentence(_, stand) => *stand == owners,
            WordLack::Place(_)
            | WordLack::Word(_)
            | WordLack::Unread(_)
            | WordLack::Finding(_)
            | WordLack::Unseconded(_) => false,
        }
    }

    /// Whether the answer of somebody who was asked ends it: of the owner, of a second person, or of the separate reader.
    pub fn is_asked(&self) -> bool {
        match self {
            WordLack::Difference(_, stand) => {
                stand.is_some_and(DifferenceStand::is_asked)
            }
            WordLack::Sentence(_, stand) => stand.is_asked(),
            WordLack::Unread(_) | WordLack::Unseconded(_) => true,
            WordLack::Place(_) | WordLack::Word(_) | WordLack::Finding(_) => false,
        }
    }

    /// Whether the separate reader, or whoever confirms the answer to what that one found, comes first.
    pub fn is_read_first(&self) -> bool {
        matches!(self, WordLack::Unread(_) | WordLack::Unseconded(_))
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
            WordLack::Unread(order) => write!(
                f,
                "a separate reader holds it against {order} first, by itself"
            ),
            WordLack::Finding(id) => {
                let (order, number) = (id.order, id.number);
                write!(
                    f,
                    "the reader found {id}, as `co decision show {order} --said` prints: `co decision word {order} --row {row} --otherwise \
                     \"f{number}: <what comes instead>; why: <why>\"` asks {OWNER}, and a second person is asked by `--otherwise \
                     \"f{number}: d1\"`, where a difference that stands there says it already, and by `--same \"f{number}: <why it is no \
                     difference>\"`"
                )
            }
            WordLack::Unseconded(id) => write!(
                f,
                "{id} is answered, and a second person says first that this holds: `co decision confirm {id}`"
            ),
            WordLack::Sentence(id, stand) => {
                let lack = &WordLack::Difference(*id, Some(*stand));
                write!(f, "a sentence of {} has no place: ", id.order)?;
                WordLackTold { lack, row }.fmt(f)
            }
            WordLack::Difference(id, stand) => {
                let order = id.order;
                let Some(stand) = stand else {
                    return write!(f, "how {id} stands with {OWNER} is not known");
                };
                match stand {
                    DifferenceStand::Settled => {
                        write!(f, "an older decision settles {id}")
                    }
                    DifferenceStand::Unconfirmed => write!(
                        f,
                        "{id} waits for a second person, who says `co decision confirm {id}`; where nobody is left for that, \
                         `co decision word {order}` asks {OWNER}"
                    ),
                    DifferenceStand::Lapsed => write!(
                        f,
                        "the older decision does not settle {id} here, and {OWNER} is not asked yet: `co decision word {order}` asks"
                    ),
                    DifferenceStand::Asked(DifferenceState::NotAsked) => write!(
                        f,
                        "{OWNER} is not asked about {id} yet: `co decision word {order}` asks"
                    ),
                    DifferenceStand::Asked(DifferenceState::Waits) => {
                        write!(f, "{id} waits for {OWNER}'s answer")
                    }
                    DifferenceStand::Asked(DifferenceState::Refused) => write!(
                        f,
                        "{OWNER} did not agree to {id}: `co decision word {order} --row {row} --drop d{}` once the row is to be \
                         built as {OWNER} said",
                        id.number
                    ),
                    DifferenceStand::Asked(DifferenceState::Agreed) => {
                        write!(f, "{OWNER} agreed to {id}")
                    }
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
