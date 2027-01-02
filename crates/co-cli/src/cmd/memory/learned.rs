//! `co memory learned`: what a member says it learned on a task or in one of its rows.

use std::{
    path::Path,
    str::FromStr,
};

use co_core::{
    Learned,
    Refusal,
    TaskId,
};
use co_store::{
    order::{
        Subtask,
        SubtaskError,
    },
    store::Store,
};

use super::propose::Proposal;
use crate::Company;

/// What the answer is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LearnedOn {
    /// The whole task.
    Task(TaskId),
    /// One of its rows.
    Row(Subtask),
}

impl FromStr for LearnedOn {
    type Err = SubtaskError;

    fn from_str(text: &str) -> Result<LearnedOn, SubtaskError> {
        match text.parse() {
            Ok(task) => Ok(LearnedOn::Task(task)),
            Err(_) => text.parse().map(LearnedOn::Row),
        }
    }
}

impl LearnedOn {
    /// Records the answer `typed` of the member that runs co, and tells what it reads: of a sentence also what makes a note of it.
    /// The sentence is recorded also where that cannot be asked.
    pub(crate) fn says(
        self,
        typed: &str,
        company: &Company<'_>,
        store: &Store,
        folder: &Path,
    ) -> Result<String, Refusal> {
        let drafted = match (&self, typed.trim().parse()) {
            (LearnedOn::Row(row), Ok(n)) => {
                Some(company.acting(store)?.draft_of(row, n)?)
            }
            _ => None,
        };
        let typed = drafted.as_deref().unwrap_or(typed).trim();
        let answer = typed.parse::<Learned>();
        let row = match self {
            LearnedOn::Task(task) => {
                let learned = answer?;
                let said = format!("{task}: learned {learned}\n");
                company.acting(store)?.learned(task.as_str(), learned)?;
                return Ok(said);
            }
            LearnedOn::Row(row) => row,
        };
        let (learned, is_sentence) = match answer {
            Ok(learned) => (learned, false),
            // One word is a slip in an id or in `nothing`.
            Err(error) if drafted.is_none() && !typed.contains(char::is_whitespace) => {
                return Err(error.into());
            }
            Err(_) if typed.contains('\n') => {
                return Err(Refusal::new("say it in one sentence, on one line"));
            }
            Err(_) => {
                let says = Some(typed.to_owned());
                (
                    Learned {
                        says,
                        ..Learned::default()
                    },
                    true,
                )
            }
        };
        let learned = company.acting(store)?.learned_in(&row, learned)?;
        let said = format!("{row}: learned {learned}\n");
        if !is_sentence {
            return Ok(said);
        }
        // What it prints asks for the rest of the note.
        company.leaves_more();
        let proposal = Proposal {
            body: typed,
            task: Some(row.task.to_string()),
            save: false,
        };
        let asks = proposal.of(company, store, folder).map_err(|why| {
            Refusal::new(format!("{said}It is kept, but makes no note yet: {why}"))
        })?;
        Ok(format!(
            "{said}{asks}\nOnce it is kept, name it: `co memory learned {row} <N-…>`.\n"
        ))
    }
}
