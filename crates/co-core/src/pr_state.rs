//! Where a pull request stands.

use std::str::FromStr;

use serde::{
    Deserialize,
    Serialize,
};

/// Where a PR stands: open, merged or closed. It is written in lowercase and read in any case: GitHub answers in
/// capitals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum PrState {
    /// Open.
    #[default]
    Open,
    /// Merged: its head and file list are final.
    Merged,
    /// Closed unmerged.
    Closed,
}

crate::named!(PrState);

/// A text that names no [`PrState`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no PR state: open, merged or closed")]
pub struct PrStateError(String);

impl FromStr for PrState {
    type Err = PrStateError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        [Self::Open, Self::Merged, Self::Closed]
            .into_iter()
            .find(|state| state.to_string().eq_ignore_ascii_case(text))
            .ok_or_else(|| PrStateError(text.to_owned()))
    }
}

crate::from_text!(PrState);
