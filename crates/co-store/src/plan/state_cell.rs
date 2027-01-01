//! A plan row's state cell as a type: what its lead or `co` wrote of where the row stands.

use std::fmt;

use thiserror::Error;

/// The cell of a row that nobody ended or holds.
pub(crate) const OPEN: &str = "open";
/// The cell of a row whose work is in.
const DONE: &str = "done";
/// The cell of a row nobody does.
pub const DROPPED: &str = "dropped";
/// What stands before the reason of a hold.
const HELD: &str = "held";

/// Where a plan row stands, as its state cell says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateCell<'c> {
    /// Nobody ended or holds it: `open`, or an empty cell.
    Open,
    /// A person holds it, for this: `held (until run 128)`.
    Held(&'c str),
    /// Its work is in, with a note where it has one: `done`, or `done (<link>)`.
    Done(Option<&'c str>),
    /// Nobody does it, with a note where it has one.
    Dropped(Option<&'c str>),
}

/// A cell that says in none of these forms where its row stands.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "the state `{0}` is none of `{OPEN}`, `{HELD} (<why>)`, `{DONE}` and `{DROPPED}`"
)]
pub struct NoState(String);

impl<'c> TryFrom<&'c str> for StateCell<'c> {
    type Error = NoState;

    fn try_from(cell: &'c str) -> Result<StateCell<'c>, NoState> {
        let cell = cell.trim();
        let (word, note) = match cell.split_once(" (") {
            Some((word, rest)) => {
                let note = rest.strip_suffix(')').map(str::trim);
                (word, Some(note.unwrap_or_default()))
            }
            None => (cell, None),
        };
        match (word, note) {
            ("" | OPEN, None) => Ok(StateCell::Open),
            (HELD, Some(why)) if !why.is_empty() => Ok(StateCell::Held(why)),
            (DONE, note) if note != Some("") => Ok(StateCell::Done(note)),
            (DROPPED, note) if note != Some("") => Ok(StateCell::Dropped(note)),
            _ => Err(NoState(cell.to_owned())),
        }
    }
}

impl fmt::Display for StateCell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (word, note) = match self {
            StateCell::Open => (OPEN, None),
            StateCell::Held(why) => (HELD, Some(why)),
            StateCell::Done(note) => (DONE, note.as_ref()),
            StateCell::Dropped(note) => (DROPPED, note.as_ref()),
        };
        f.write_str(word)?;
        note.map_or(Ok(()), |note| write!(f, " ({note})"))
    }
}
