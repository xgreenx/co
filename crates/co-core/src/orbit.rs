//! How soon a task is wanted.

use std::str::FromStr;

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Refusal,
    named,
};

/// How soon an open task is wanted, the soonest first.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Orbit {
    /// Work on it goes before all else.
    Now,
    /// It comes once a task on [`Orbit::Now`] leaves room.
    Next,
    /// It waits.
    Later,
}

crate::named!(Orbit);

impl FromStr for Orbit {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Orbit, Refusal> {
        named(text).ok_or_else(|| {
            Refusal::new(format!("no orbit {text:?}; orbits: now, next, later"))
        })
    }
}
