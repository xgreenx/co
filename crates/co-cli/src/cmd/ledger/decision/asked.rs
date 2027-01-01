//! What `co decision add` prints while an answer is missing: the questions, the
//! decisions nearest to the new one, and the
//! line to send again.

use std::fmt;

use co_core::Refusal;
use co_ledger::{
    Projects,
    decisions::{
        Ledger,
        Moment,
    },
};
use co_store::task::Tasks as _;
use shlex::try_quote;

use super::{
    DecisionAdd,
    Whom,
};
use crate::cmd::ledger::Office;

/// The questions, each with its flag.
const QUESTIONS: &str = include_str!("questions.txt");
/// How many of the decisions that hold already are shown.
const NEAREST: usize = 3;
/// What stands in the line where an answer is missing.
const MISSING: &str = "…";

/// The questions of a decision that lacks an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The lines of those that hold for the same task or level and are nearest to it, best first.
    pub near: Vec<String>,
    /// The call to send again, its words quoted for the shell.
    pub line: String,
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(QUESTIONS)?;
        if !self.near.is_empty() {
            writeln!(f, "\nNearest that hold:")?;
            for line in &self.near {
                writeln!(f, "- {line}")?;
            }
        }
        writeln!(f, "\n{}", self.line)
    }
}

impl DecisionAdd {
    /// Its questions, with `words` for its words, on `ledger` as `office` reads it now.
    pub(crate) fn asks(
        &self,
        words: &str,
        ledger: &Ledger,
        office: &Office<'_>,
    ) -> Result<Asked, Refusal> {
        let moment = Moment::at(office.store, office.today());
        let holding = match (&self.reach.whom, &self.task) {
            (Some(Whom::Wider(level)), _) => Some(ledger.holding_for(level, &moment)),
            (Some(Whom::Task(task)), _) | (_, Some(task)) => Some(ledger.holding(
                &office.store.load(task.as_str())?,
                &Projects::of(office.build)?,
                &moment,
            )),
            (_, None) => None,
        };
        let text = format!("{} {words}", self.settles.as_deref().unwrap_or_default());
        let near = holding.map(|holding| {
            holding
                .near(&text, NEAREST)
                .iter()
                .map(|held| held.line())
                .collect()
        });
        Ok(Asked {
            near: near.unwrap_or_default(),
            line: self.again(words)?,
        })
    }

    /// The call that records it with `words`, each answer given so far in place and `…` for each missing one.
    fn again(&self, words: &str) -> Result<String, Refusal> {
        let answer = |given: Option<String>| given.unwrap_or_else(|| MISSING.to_owned());
        let reach = &self.reach;
        let of_task = !matches!(reach.whom, Some(Whom::Wider(_)));
        let flags = [
            ("said", self.said.map(|said| said.to_string())),
            ("source", self.source.as_ref().map(ToString::to_string)),
            ("settles", Some(answer(self.settles.clone()))),
            ("task", self.task.as_ref().map(ToString::to_string)),
            ("keeps", self.keeps.clone()),
            ("words", self.word.is_none().then(|| words.to_owned())),
            ("word", self.word.map(|word| word.to_string())),
            (
                "for",
                Some(answer(reach.whom.as_ref().map(ToString::to_string))),
            ),
            (
                "rows",
                of_task.then(|| answer(reach.rows.as_ref().map(ToString::to_string))),
            ),
            (
                "ends",
                Some(answer(reach.ends.as_ref().map(ToString::to_string))),
            ),
            (
                "replaces",
                Some(answer(self.replaces.map(|replaces| replaces.to_string()))),
            ),
            (
                "feature",
                match (&self.feature, &self.features) {
                    (None, Some(_)) => None,
                    (feature, _) => {
                        Some(answer(feature.as_ref().map(ToString::to_string)))
                    }
                },
            ),
            (
                "features",
                self.features
                    .as_ref()
                    .map(|file| file.display().to_string()),
            ),
        ];
        let mut call = "bin/co decision add".to_owned();
        for (name, value) in flags {
            if let Some(value) = value {
                let quoted = try_quote(&value)
                    .map_err(|error| Refusal::new(format!("--{name}: {error}")))?;
                call.push_str(&format!(" --{name} {quoted}"));
            }
        }
        Ok(call)
    }
}
