//! How a difference from an order of the owner's stands with the owner: known without any of its words.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    DifferenceId,
    company::OWNER,
};
use serde::{
    Deserialize,
    Serialize,
};

/// How a difference stands with the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceState {
    /// No question asks about it: none went out, or it was taken back.
    NotAsked,
    /// The owner has the question.
    Waits,
    /// The owner said yes to it.
    Agreed,
    /// The owner said no, or something else, such as a yes with a condition.
    Refused,
}

impl fmt::Display for DifferenceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DifferenceState::NotAsked => write!(f, "{OWNER} is not asked yet"),
            DifferenceState::Waits => write!(f, "it waits for {OWNER}"),
            DifferenceState::Agreed => write!(f, "{OWNER} agreed"),
            DifferenceState::Refused => write!(
                f,
                "{OWNER} gave no plain yes to it: read the answer, then drop it or say what is done otherwise"
            ),
        }
    }
}

/// How a difference stands on a row, or on a sentence: with the owner, or by an older decision of the owner's that is said to settle
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifferenceStand {
    /// As the owner's answer leaves it.
    Asked(DifferenceState),
    /// An older decision is said to settle it, and no second person has said whether it does.
    Unconfirmed,
    /// An older decision settles it, as a second person confirmed.
    Settled,
    /// The older decision does not settle it: a second person doubts that, or it does not hold or reach so far by now.
    Lapsed,
}

impl DifferenceStand {
    /// Whether a row may do what the difference says: every place that lets work go on asks this.
    pub fn goes_ahead(self) -> bool {
        matches!(
            self,
            DifferenceStand::Asked(DifferenceState::Agreed) | DifferenceStand::Settled
        )
    }

    /// Whether the owner has the question, or has answered it.
    pub fn is_put(self) -> bool {
        matches!(
            self,
            DifferenceStand::Asked(
                DifferenceState::Waits
                    | DifferenceState::Agreed
                    | DifferenceState::Refused
            )
        )
    }

    /// Whether somebody who was asked has to answer: the owner, or a second person.
    pub fn is_asked(self) -> bool {
        matches!(
            self,
            DifferenceStand::Asked(DifferenceState::Waits) | DifferenceStand::Unconfirmed
        )
    }
}

impl fmt::Display for DifferenceStand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DifferenceStand::Asked(state) => state.fmt(f),
            DifferenceStand::Unconfirmed => f.write_str(
                "an older decision is said to settle it, which a second person has not confirmed yet",
            ),
            DifferenceStand::Settled => {
                f.write_str("an older decision settles it, as a second person confirmed")
            }
            DifferenceStand::Lapsed => write!(
                f,
                "the older decision does not settle it, and {OWNER} is not asked yet"
            ),
        }
    }
}

/// How each of some differences stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DifferenceStates(BTreeMap<DifferenceId, DifferenceState>);

impl FromIterator<(DifferenceId, DifferenceState)> for DifferenceStates {
    fn from_iter<I: IntoIterator<Item = (DifferenceId, DifferenceState)>>(
        states: I,
    ) -> DifferenceStates {
        DifferenceStates(states.into_iter().collect())
    }
}

impl DifferenceStates {
    /// That of `id`.
    pub fn of(&self, id: DifferenceId) -> DifferenceState {
        self.0
            .get(&id)
            .copied()
            .unwrap_or(DifferenceState::NotAsked)
    }
}
