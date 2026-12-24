//! A time as GitHub writes it, `2026-12-01T10:00:00Z`: co's `At` reads only its own `+00:00` form, so GitHub's go
//! through `jiff` here, the one place co-github reads one.

use std::str::FromStr;

use co_core::At;
use jiff::Timestamp;
use serde::{Deserialize, Deserializer};

/// A time GitHub wrote, held as co's `At`, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Stamp(pub(crate) At);

impl Stamp {
    /// Reads a field of co's `At` written in GitHub's form, for a type the crate hands out.
    pub(crate) fn at<'de, D: Deserializer<'de>>(found: D) -> Result<At, D::Error> {
        Self::deserialize(found).map(|stamp| stamp.0)
    }
}

impl FromStr for Stamp {
    type Err = jiff::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(At::from(text.parse::<Timestamp>()?)))
    }
}

impl TryFrom<String> for Stamp {
    type Error = jiff::Error;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
