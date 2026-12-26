//! What a task is for, as its `intake.md` says it.

use crate::{
    plan::sentences_of,
    unmarked,
};

/// What the goal's item in an `intake.md` starts with; it runs over the lines after it to the next item or heading.
const GOAL: &str = "- **Goal**:";

/// The goal of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    /// All of its item, on one line.
    pub whole: String,
    /// Its first sentence, without marks.
    pub sentence: String,
}

impl Goal {
    /// The goal that `intake`, a task's `intake.md`, gives; none where it gives none or leaves it empty.
    pub fn of(intake: &str) -> Option<Goal> {
        let mut lines = intake.lines().skip_while(|line| !line.starts_with(GOAL));
        let first = lines.next()?.strip_prefix(GOAL)?;
        let rest =
            lines.take_while(|line| !line.starts_with("- ") && !line.starts_with('#'));
        let lines: Vec<&str> = [first].into_iter().chain(rest).map(str::trim).collect();
        let written = lines.iter().skip_while(|line| line.is_empty());
        let paragraph: Vec<&str> = written
            .take_while(|line| !line.is_empty())
            .copied()
            .collect();
        let paragraph = paragraph.join(" ");
        if paragraph.is_empty() {
            return None;
        }
        let end = paragraph.find(". ").map_or(paragraph.len(), |at| at + 1);
        Some(Goal {
            whole: lines.join(" "),
            sentence: unmarked(&paragraph[..end]),
        })
    }

    /// The goal of the words `said`, as the intake's item holds them; none where they are empty. Its lines are one
    /// item, so a list in them stays part of the goal.
    pub fn said(said: &str) -> Option<Goal> {
        let words: Vec<&str> = said.split_whitespace().collect();
        Goal::of(&format!("{GOAL} {}", words.join(" ")))
    }

    /// The sentences of the whole goal, as a reader takes them in.
    pub fn sentences(&self) -> Vec<String> {
        sentences_of(&self.whole)
    }
}
