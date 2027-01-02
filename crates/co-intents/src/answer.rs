//! What a check found, as types and as a text.

use crate::truth::Truth;
use std::fmt;

/// How many paths of one name the text shows.
const SHOWN: usize = 4;

/// What a check found.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    /// The check's name.
    pub check: String,
    /// The crates that were read. It holds for them alone, and for no code that a `cfg` leaves out.
    pub crates: Vec<String>,
    /// Whether tests were read.
    pub tests: bool,
    /// What each name in the check stands for.
    pub meant: Vec<Meant>,
    /// The places that the check is about, by file and line.
    pub places: Vec<Found>,
    /// How many places its lines `where` leave out.
    pub left: usize,
    /// The functions named in `find call of` that code which was not read runs too: those runs are no places here.
    pub elsewhere: Vec<String>,
    /// Whether it came to its end. Where the time ended it, another run may know more.
    pub finished: bool,
}

/// A name in a check and what it stands for.
#[derive(Debug, PartialEq, Eq)]
pub struct Meant {
    /// The name.
    pub said: String,
    /// The paths of what it names.
    pub paths: Vec<String>,
}

/// A place that a check is about.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    /// The file, as the compiler was given it.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
    /// The function that it stands in.
    pub function: String,
    /// Whether what the check asks holds there.
    pub truth: Truth,
}

impl Answer {
    /// How many places it holds at, does not hold at, and is not known at.
    pub fn counted(&self) -> (usize, usize, usize) {
        let mut counted = (0, 0, 0);
        for place in &self.places {
            match place.truth {
                Truth::Holds => counted.0 += 1,
                Truth::DoesNotHold(_) => counted.1 += 1,
                Truth::NotKnown(_) => counted.2 += 1,
            }
        }
        counted
    }
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "check {}", self.check)?;
        writeln!(
            f,
            "  read: {} crates, {} tests and without what a `cfg` leaves out",
            self.crates.len(),
            if self.tests { "with" } else { "without" }
        )?;
        for Meant { said, paths } in &self.meant {
            let more = match paths.len().saturating_sub(SHOWN) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let shown = &paths[..paths.len().min(SHOWN)];
            writeln!(f, "  {said}: {}{more}", shown.join(", "))?;
        }
        for place in &self.places {
            let (word, why) = match &place.truth {
                Truth::Holds => ("holds", ""),
                Truth::DoesNotHold(why) => ("DOES NOT HOLD", why.as_str()),
                Truth::NotKnown(why) => ("not known", why.as_str()),
            };
            write!(
                f,
                "  {word:<13}  {}:{}  in {}",
                place.file, place.line, place.function
            )?;
            if !why.is_empty() {
                write!(f, ": {why}")?;
            }
            writeln!(f)?;
        }
        if self.places.is_empty() {
            writeln!(f, "  NO PLACE: the check is about nothing in this code")?;
        }
        for path in &self.elsewhere {
            writeln!(
                f,
                "  ALSO RUN ELSEWHERE: {path}, by its trait, in code that was not read"
            )?;
        }
        if !self.finished {
            writeln!(f, "  NOT FINISHED: the time was over")?;
        }
        let (holds, not, open) = self.counted();
        writeln!(
            f,
            "  {holds} hold, {not} do not hold, {open} not known, {} left out by `where`",
            self.left
        )
    }
}
