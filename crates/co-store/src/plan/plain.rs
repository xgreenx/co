//! What a row is in plain words.

use super::WHAT;

/// What a row is, for a reader who does not work on it, as its three cells say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plain {
    /// What it does: the `what` cell.
    pub what: String,
    /// What was wrong without it: the `why` cell; none for an empty one.
    pub why: Option<String>,
    /// What it gives: the `gives` cell; none for an empty one.
    pub gives: Option<String>,
}

impl Plain {
    /// That of the row whose cells `get` gives by their headings; none where nobody wrote what it does.
    pub(crate) fn of(get: impl Fn(&str) -> Option<String>) -> Option<Plain> {
        let written = |heading| get(heading).filter(|cell| !cell.is_empty());
        Some(Plain {
            what: written(WHAT)?,
            why: written("why"),
            gives: written("gives"),
        })
    }
}
