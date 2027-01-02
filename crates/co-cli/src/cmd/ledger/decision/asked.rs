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
use crate::cmd::{
    ledger::Office,
    word::Quoted,
};

/// The questions, each with its flag.
const QUESTIONS: &str = include_str!("questions.txt");
/// The same for what each sentence of the owner's needs.
const PLACES: &str = include_str!("places.txt");
/// How many of the decisions that hold already are shown.
const NEAREST: usize = 3;
/// What stands in the line where an answer is missing.
const MISSING: &str = "…";

/// The questions of a decision that lacks an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The lines of those that hold for the same task or level and are nearest to it, best first.
    pub near: Vec<String>,
    /// The message and the question that its recorder reads whole before they are kept, where that is still to be done.
    pub read: Option<String>,
    /// Each sentence that the owner typed, by its number, where each needs a place.
    pub sentences: Vec<String>,
    /// The call to send again, its words quoted for the shell.
    pub line: String,
}

impl fmt::Display for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(read) = &self.read {
            writeln!(
                f,
                "Every member will read all of this, behind the decision. Read it, and name to --keep the words on a task \
                 whose texts stay with its members, \"T-0001=<words>\", once for each, or none:"
            )?;
            write!(f, "{}", Quoted(read))?;
        }
        f.write_str(QUESTIONS)?;
        if !self.sentences.is_empty() {
            f.write_str(PLACES)?;
            for sentence in &self.sentences {
                writeln!(f, "{sentence}")?;
            }
        }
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
    /// Its questions, with `words` for its words and what is still to `read`, on `ledger` as `office` reads it now.
    pub(crate) fn asks(
        &self,
        (words, read): (&str, Option<String>),
        sentences: Vec<String>,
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
        let worded = sentences.is_empty() || self.says.says().says_otherwise();
        let lacks: Vec<&str> = read
            .as_ref()
            .map(|_| "keep")
            .into_iter()
            .chain((!worded).then_some("otherwise"))
            .collect();
        Ok(Asked {
            near: near.unwrap_or_default(),
            line: self.again(words, &lacks)?,
            sentences,
            read,
        })
    }

    /// The call that records it with `words`, each answer given so far in place and `…` for each missing one, `lacks`
    /// too.
    fn again(&self, words: &str, lacks: &[&'static str]) -> Result<String, Refusal> {
        let answer = |given: Option<String>| given.unwrap_or_else(|| MISSING.to_owned());
        let reach = &self.reach;
        let of_task = !matches!(reach.whom, Some(Whom::Wider(_)));
        let flags = [
            ("said", self.said.map(|said| said.to_string())),
            ("source", self.source.as_ref().map(ToString::to_string)),
            ("settles", Some(answer(self.settles.clone()))),
            ("task", self.task.as_ref().map(ToString::to_string)),
            ("keeps", self.keeps.clone()),
            (
                "words",
                (self.word.is_none() && self.message.is_none()).then(|| words.to_owned()),
            ),
            ("message", self.message.clone()),
            ("on", self.on.clone()),
            ("item", self.item.map(|n| n.to_string())),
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
        let keeps = self
            .keep
            .iter()
            .map(|keep| ("keep", Some(keep.to_string())));
        let says = self.says.given();
        let says = says.into_iter().map(|(name, value)| (name, Some(value)));
        let lacks = lacks.iter().map(|name| (*name, Some(MISSING.to_owned())));
        for (name, value) in flags.into_iter().chain(keeps).chain(says).chain(lacks) {
            if let Some(value) = value {
                let quoted = try_quote(&value)
                    .map_err(|error| Refusal::new(format!("--{name}: {error}")))?;
                call.push_str(&format!(" --{name} {quoted}"));
            }
        }
        Ok(call)
    }
}
