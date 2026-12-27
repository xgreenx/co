//! What a row is in plain words.

use std::iter;

use super::WHAT;

/// The columns of the two cells beside [`WHAT`].
const WHY: &str = "why";
const GIVES: &str = "gives";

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
            why: written(WHY),
            gives: written(GIVES),
        })
    }

    /// Its cells, each with its heading.
    pub fn cells(&self) -> Vec<(&'static str, &str)> {
        let others = [(WHY, &self.why), (GIVES, &self.gives)];
        let others = others
            .into_iter()
            .filter_map(|(heading, cell)| Some((heading, cell.as_deref()?)));
        iter::once((WHAT, self.what.as_str()))
            .chain(others)
            .collect()
    }
}
