//! How soon a task is wanted.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Refusal;

/// How soon an open task is wanted, the soonest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all(serialize = "UPPERCASE", deserialize = "lowercase"))]
pub enum Orbit {
    /// Work on it goes before all else.
    Now,
    /// It comes once a task on [`Orbit::Now`] leaves room.
    Next,
    /// It waits.
    Later,
}

impl Orbit {
    /// Every orbit, the soonest first.
    const ALL: [Orbit; 3] = [Orbit::Now, Orbit::Next, Orbit::Later];
}

impl fmt::Display for Orbit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Orbit::Now => "now",
            Orbit::Next => "next",
            Orbit::Later => "later",
        })
    }
}

impl FromStr for Orbit {
    type Err = Refusal;

    fn from_str(text: &str) -> Result<Orbit, Refusal> {
        Orbit::ALL
            .into_iter()
            .find(|orbit| orbit.to_string() == text)
            .ok_or_else(|| Refusal::new(format!("no orbit {text:?}; orbits: now, next, later")))
    }
}
