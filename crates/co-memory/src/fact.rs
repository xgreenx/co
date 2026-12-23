//! A fact of the memory graph, by its id.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A fact's id in the graph, `F148`: every store answers with the graph's own numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FactId(pub u32);

/// A fact id that does not parse.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a fact id, F<number>: {0:?}")]
pub struct FactIdError(String);

impl FromStr for FactId {
    type Err = FactIdError;

    /// `F148` or `148`, around blanks, as a picker writes an id it was shown.
    fn from_str(text: &str) -> Result<FactId, FactIdError> {
        let digits = text.trim().trim_start_matches('F');
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(FactIdError(text.to_owned()));
        }
        digits.parse().map(FactId).map_err(|_| FactIdError(text.to_owned()))
    }
}

impl fmt::Display for FactId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "F{}", self.0)
    }
}
