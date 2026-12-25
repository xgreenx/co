//! What was seen live of a row that changes a program: the line that `co finish` ends it with.

use std::fmt;
use std::str::FromStr;

use co_core::{Refusal, Refuses};
use thiserror::Error;

use super::{Done, Ending, Proof};

/// The fewest words that tell what was looked at and what it showed, its links aside.
const FEWEST: usize = 3;

/// What was run or looked at, where, and what it showed, in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen(String);

/// A text that says nothing of what was seen.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} does not say what was seen: in one line, what you ran or looked at, where, and what it showed")]
pub struct SeenError(String);

impl Refuses for SeenError {}

impl FromStr for Seen {
    type Err = SeenError;

    fn from_str(text: &str) -> Result<Seen, SeenError> {
        let line = text.trim();
        let words = line.split_whitespace().filter(|word| !word.contains("://"));
        match words.count() >= FEWEST && line.lines().count() == 1 {
            true => Ok(Seen(line.to_owned())),
            false => Err(SeenError(text.to_owned())),
        }
    }
}

impl fmt::Display for Seen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Ending<'_> {
    /// Whether its row, which leaves `results`, changes a program: its label is marked `[build]`, or it bears no mark and
    /// leaves a pull request or another page. A file, a message and a decision are something to read.
    fn changes_a_program(&self, results: &[String]) -> bool {
        let label = &self.row.label;
        match (label.contains("[no build]"), label.contains("[build]")) {
            (true, _) => false,
            (false, true) => true,
            (false, false) => results.iter().any(|result| {
                let Ok(proof) = result.parse();
                matches!(proof, Proof::Request(_) | Proof::Link(_))
            }),
        }
    }

    /// Refuses the end that `done` tells of, by which its row leaves `results`, without a word of what was seen, with the
    /// command that goes through: the one typed, and what it lacks.
    pub(crate) fn seen(&self, done: Done<'_>, results: &[String]) -> Result<(), Refusal> {
        if done.seen.is_some() || !self.changes_a_program(results) {
            return Ok(());
        }
        let (task, id) = (&self.task.id, self.row.id());
        let typed = done.results.iter();
        let typed: String = typed
            .map(|proof| format!(" --result {:?}", proof.to_string()))
            .collect();
        Err(Refusal::new(format!(
            "row {id} of {task} changes a program, so it ends with what was seen of it live. Look at it where it runs, \
             then say in one line what you ran or looked at, where, and what it showed:\nco finish {task} {id}{typed} \
             --seen \"<what, where, what it showed>\"\nNot live yet? Then the row stays open until it is."
        )))
    }
}
