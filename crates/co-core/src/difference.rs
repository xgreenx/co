//! The id of a difference: one thing that will be otherwise than an order of the owner's says.

use std::{
    fmt,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    refusal::Refuses,
    row_id::DecisionId,
};

/// A difference from an order, `P-0001/d1`: the order and its number there, from 1.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct DifferenceId {
    /// The order.
    pub order: DecisionId,
    /// Its number among the order's differences.
    pub number: usize,
}

/// A text that is no difference's id.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{0}` is no difference: write its decision and its number from 1, `P-0001/d2`")]
pub struct DifferenceIdError(String);

impl Refuses for DifferenceIdError {}

impl fmt::Display for DifferenceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/d{}", self.order, self.number)
    }
}

impl FromStr for DifferenceId {
    type Err = DifferenceIdError;

    fn from_str(text: &str) -> Result<DifferenceId, DifferenceIdError> {
        let read = || {
            let (order, number) = text.split_once("/d")?;
            let id = DifferenceId {
                order: order.parse().ok()?,
                number: number.parse().ok()?,
            };
            (id.number > 0 && id.to_string() == text).then_some(id)
        };
        read().ok_or_else(|| DifferenceIdError(text.to_owned()))
    }
}

crate::as_text!(DifferenceId);
