//! What was seen live of a row that changes a program: the line that `co finish` ends it with.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    Refusal,
    Refuses,
};
use thiserror::Error;

use super::{
    Done,
    Ending,
    Proof,
    met::Asked,
    whole::Whole,
};

/// The fewest words that tell what was looked at and what it showed, its links aside.
const FEWEST: usize = 3;

/// What was run or looked at, where, and what it showed, in one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveLook(String);

/// A text that says nothing of what was seen.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} does not say what was seen: in one line, what you ran or looked at, where, and what it showed"
)]
pub struct LiveLookError(String);

impl Refuses for LiveLookError {}

impl FromStr for LiveLook {
    type Err = LiveLookError;

    fn from_str(text: &str) -> Result<LiveLook, LiveLookError> {
        let line = text.trim();
        let words = line.split_whitespace().filter(|word| !word.contains("://"));
        match words.count() >= FEWEST && line.lines().count() == 1 {
            true => Ok(LiveLook(line.to_owned())),
            false => Err(LiveLookError(text.to_owned())),
        }
    }
}

impl fmt::Display for LiveLook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Ending<'_> {
    /// Whether its row, which leaves `results`, changes a program: its mark says so, or it bears none and leaves a pull
    /// request or another page. A file, a message and a decision are something to read.
    fn changes_a_program(&self, results: &[String]) -> bool {
        self.row.builds().unwrap_or_else(|| {
            results.iter().any(|result| {
                let Ok(proof) = result.parse();
                matches!(proof, Proof::Request(_) | Proof::Link(_))
            })
        })
    }

    /// Refuses the end that `done` tells of, by which its row leaves `results`, while a word of what was seen, of a
    /// sentence of `whole` or of what `asked` tells is missing, with the command to send: the one typed, and what it lacks.
    pub(crate) fn told(
        &self,
        done: Done<'_>,
        results: &[String],
        whole: &Whole,
        asked: &Asked,
    ) -> Result<(), Refusal> {
        let unseen = done.seen.is_none() && self.changes_a_program(results);
        if !unseen && whole.open.is_empty() && asked.answered() {
            return Ok(());
        }
        let (task, id) = (&self.task.id, self.row.id());
        let mut why = String::new();
        let quoted = |flag, text: String| {
            format!(" --{flag} {}", shlex::try_quote(&text).unwrap_or_default())
        };
        let left = done
            .results
            .iter()
            .map(|proof| quoted("result", proof.to_string()));
        let parts = done.parts.iter().map(|part| format!(" --part {part}"));
        let met = done
            .met
            .iter()
            .map(|answer| quoted("met", answer.to_string()));
        let mut typed: String = left.chain(parts).chain(met).collect();
        typed.extend(done.seen.map(|seen| quoted("seen", seen.to_string())));
        if unseen {
            why += &format!(
                "It changes a program, so say what was seen of it live. Look at it where it runs, then say in one line \
                 what you ran or looked at, where, and what it showed. Not live yet, or is what shows it still to come? \
                 Then it stays open until it was seen: `co remind add <day> \"<what to see>\" --row {task}/{id}` asks \
                 you then.\n"
            );
            typed += " --seen \"<what, where, what it showed>\"";
        }
        if !whole.open.is_empty() {
            why += &format!(
                "Each sentence of its text, and each that another row gave it, is done or has a row of its own. Nobody answered for these:{whole}\nWhat is \
                 not done goes to an open row: `--part <number>=<row>`.\n"
            );
            typed += &whole.lacks();
        }
        if !asked.answered() {
            why += &format!(
                "This went wrong on the way, by the records, the dearest first:{asked}\nFor each, what keeps it from the \
                 next member? A note you wrote (`co memory propose`), a fault in one \
                 line for the list of gripes, or why it was a single case.\n"
            );
            typed += &asked.lacks();
        }
        Err(Refusal::new(format!(
            "row {id} of {task} does not end yet.\n{why}co finish {task} {id}{typed}"
        )))
    }
}
