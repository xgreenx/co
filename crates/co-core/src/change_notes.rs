//! The notes in the repository of co's own code: what a change of it changes for whoever uses co.

use std::fmt;

/// Their folder.
pub const NOTES: &str = "changes/";
/// How the name of one ends whose change asks something of a company.
pub const NOTE_ASKS: &str = ".do.md";

/// A change of co's own code that has none: a reminder for its author, which refuses nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LacksNote;

impl LacksNote {
    /// Where the code of a crate lies that runs; its tests lie beside that.
    const RUNS: &str = "/src/";

    /// That a change of `files` has none; nothing where one of them is a note, and where none is code that runs.
    pub fn of(files: &[String]) -> Option<LacksNote> {
        let is_told = files.iter().any(|file| file.starts_with(NOTES));
        let runs = files.iter().any(|file| file.contains(LacksNote::RUNS));
        (runs && !is_told).then_some(LacksNote)
    }
}

impl fmt::Display for LacksNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "It has no note in `{NOTES}`. Does whoever uses co see the change? Then add one before its review: a file such as \
             `{NOTES}faster-plan.changed.md` with one list item, or one that ends with `{NOTE_ASKS}` where a company has to do \
             something. A change that nobody notices needs none."
        )
    }
}
