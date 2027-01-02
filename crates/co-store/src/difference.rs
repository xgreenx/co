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

impl DifferenceState {
    /// Whether a row may do what the difference says, `state` being how that stands; nobody told where there is none.
    pub fn goes_ahead(state: Option<DifferenceState>) -> bool {
        state == Some(DifferenceState::Agreed)
    }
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
    /// Whether none is known.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// That of `id`.
    pub fn of(&self, id: DifferenceId) -> DifferenceState {
        self.0
            .get(&id)
            .copied()
            .unwrap_or(DifferenceState::NotAsked)
    }
}
