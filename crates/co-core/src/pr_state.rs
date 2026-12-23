//! Where a pull request stands.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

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

impl fmt::Display for PrState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Open => "open",
            Self::Merged => "merged",
            Self::Closed => "closed",
        })
    }
}

/// A text that names no [`PrState`].
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no PR state: open, merged or closed")]
pub struct PrStateError(String);

impl FromStr for PrState {
    type Err = PrStateError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text.to_ascii_lowercase().as_str() {
            "open" => Ok(Self::Open),
            "merged" => Ok(Self::Merged),
            "closed" => Ok(Self::Closed),
            _ => Err(PrStateError(text.to_owned())),
        }
    }
}

impl TryFrom<String> for PrState {
    type Error = PrStateError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
