//! What an index tells of a part of its commit that was not read.

use std::path::Path;

/// How many parts that are missing for one reason get a line each.
const EACH: usize = 3;

/// A part of a commit that was not read, out of the sentence that tells it, such as `The code below `shop` was not read`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Missing<'s> {
    of: Of,
    /// The folder or the file that the sentence names; empty for all of its kind.
    place: &'s str,
}

/// What stands in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Rust,
    /// The tests alone.
    Tests,
    Contracts,
    Scripts,
}

impl<'s> Missing<'s> {
    pub(crate) fn of(sentence: &'s str) -> Missing<'s> {
        const KINDS: [(&str, Of); 5] = [
            ("None of the tests", Of::Tests),
            ("The tests", Of::Tests),
            ("The contracts", Of::Contracts),
            ("The Solidity", Of::Contracts),
            ("The JavaScript", Of::Scripts),
        ];
        let kind = KINDS
            .into_iter()
            .find(|(begins, _)| sentence.starts_with(begins));
        Missing {
            of: kind.map_or(Of::Rust, |(_, of)| of),
            place: sentence.split('`').nth(1).unwrap_or_default(),
        }
    }

    /// Whether `other` is this one or a part of it: with the code its tests are missing too.
    pub(crate) fn holds(self, other: Missing<'_>) -> bool {
        let is_of = self.of == other.of || (self.of, other.of) == (Of::Rust, Of::Tests);
        is_of && Path::new(other.place).starts_with(self.place)
    }

    /// The lines that tell of `parts`, which are missing for one reason: `why`.
    pub(crate) fn told(parts: &[String], why: &str) -> Vec<String> {
        let shown = match parts.len() > EACH {
            true => EACH,
            false => parts.len(),
        };
        let (each, more) = parts.split_at(shown);
        let lines = each.iter().map(|part| format!("- {part}: {why}"));
        let more = (!more.is_empty()).then(|| format!("- {} more: {why}", more.len()));
        lines.chain(more).collect()
    }
}
