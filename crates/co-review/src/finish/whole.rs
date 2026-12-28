//! The sentences of a row's text and those that ended rows gave it, each of which is done or has another row when the
//! row ends.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    str::FromStr,
};

use co_core::{
    Body,
    Finished,
    PartEnd,
    Refusal,
    Refuses,
    TaskId,
};
use thiserror::Error;

use super::{
    Done,
    Ending,
};

/// What stands for a sentence that is done.
const DONE: &str = "done";

/// What a member says of some of a row's sentences: `1,3-5=done`, or `2=Menu` for the row that has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    numbers: Numbers,
    /// The row that has them now, one of another task as `T-0001/Menu`; none where they are done.
    row: Option<String>,
}

/// A text that says nothing of a row's sentences.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error(
    "{0:?} says of no sentence how it stands: `1,3-5=done`, or `2=<the row that has it now>`"
)]
pub struct PartError(String);

impl Refuses for PartError {}

impl FromStr for Part {
    type Err = PartError;

    fn from_str(text: &str) -> Result<Part, PartError> {
        let refused = || PartError(text.to_owned());
        let (numbers, stands) = text.split_once('=').ok_or_else(refused)?;
        let numbers = numbers.parse().map_err(|NoNumbers| refused())?;
        let stands = stands.trim();
        if stands.is_empty() || stands.contains(char::is_whitespace) {
            return Err(refused());
        }
        Ok(Part {
            numbers,
            row: (stands != DONE).then(|| stands.to_owned()),
        })
    }
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}={}",
            self.numbers,
            self.row.as_deref().unwrap_or(DONE)
        )
    }
}

/// Numbers as a member types them: `1,3-5`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Numbers(pub(crate) BTreeSet<usize>);

/// A text that names no numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoNumbers;

impl FromStr for Numbers {
    type Err = NoNumbers;

    fn from_str(text: &str) -> Result<Numbers, NoNumbers> {
        let mut told = BTreeSet::new();
        for range in text.split(',') {
            let (first, last) = range.split_once('-').unwrap_or((range, range));
            let [first, last] = [first, last]
                .map(|number| number.trim().parse::<u8>().map_err(|_| NoNumbers));
            let (first, last) = (first?, last?);
            if first == 0 || first > last {
                return Err(NoNumbers);
            }
            told.extend((first..=last).map(usize::from));
        }
        Ok(Numbers(told))
    }
}

impl fmt::Display for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for &number in &self.0 {
            match runs.last_mut() {
                Some((_, last)) if *last + 1 == number => *last = number,
                _ => runs.push((number, number)),
            }
        }
        for (at, (first, last)) in runs.into_iter().enumerate() {
            f.write_str(if at == 0 { "" } else { "," })?;
            match first == last {
                true => write!(f, "{first}")?,
                false => write!(f, "{first}-{last}")?,
            }
        }
        Ok(())
    }
}

/// How the sentences of a row stand by what `co finish` was told.
pub(crate) struct Whole {
    /// Each sentence, with the row that has it now.
    pub(crate) parts: Vec<PartEnd>,
    /// The numbers of those nobody answered for.
    pub(crate) open: BTreeSet<usize>,
}

impl Whole {
    /// What the refused command lacks: a flag for the open sentences, whose answer is still to be put in.
    pub(crate) fn lacks(&self) -> String {
        format!(
            " --part \"{}=<{DONE}, or the row that has it now>\"",
            Numbers(self.open.clone())
        )
    }
}

/// The sentences by number, the open ones alone.
impl fmt::Display for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (number, part) in (1..)
            .zip(&self.parts)
            .filter(|(number, _)| self.open.contains(number))
        {
            write!(f, "\n{number}. {}", part.says)?;
        }
        Ok(())
    }
}

impl Ending<'_> {
    /// How each sentence of its row's text, and each that another row gave it, stands by the parts of `done`. Refused where one names a sentence that is not
    /// there, answers twice for one, or names a row that is not open or is this one.
    pub(crate) fn whole(&self, done: Done<'_>) -> Result<Whole, Refusal> {
        let (task, id) = (&self.task.id, self.row.id());
        let mut sentences = self.row.sentences();
        for given in self.given() {
            if !sentences.contains(given) {
                sentences.push(given.clone());
            }
        }
        let mut told: BTreeMap<usize, Option<&str>> = BTreeMap::new();
        for part in done.parts {
            if let Some(row) = &part.row {
                self.has_it_now(row)?;
            }
            for &number in &part.numbers.0 {
                if number > sentences.len() {
                    return Err(Refusal::new(format!(
                        "row {id} of {task} has no sentence {number}: there are {}.",
                        sentences.len()
                    )));
                }
                if told.insert(number, part.row.as_deref()).is_some() {
                    return Err(Refusal::new(format!(
                        "--part answers twice for sentence {number}."
                    )));
                }
            }
        }
        let open = (1..=sentences.len()).filter(|number| !told.contains_key(number));
        Ok(Whole {
            open: open.collect(),
            parts: (1..)
                .zip(sentences)
                .map(|(number, says)| PartEnd {
                    says,
                    row: told.get(&number).copied().flatten().map(str::to_owned),
                })
                .collect(),
        })
    }

    /// The sentences that rows gave its row as they last ended.
    fn given(&self) -> impl Iterator<Item = &String> {
        self.tasks.iter().flat_map(|task| {
            let mut ends: BTreeMap<&str, &Finished> = BTreeMap::new();
            for event in &task.events {
                if let Body::Finished(end) = &event.body {
                    ends.insert(&end.row, end);
                }
            }
            let parts = ends.into_values().flat_map(|end| &end.parts);
            let own = parts.filter(|part| {
                part.row
                    .as_ref()
                    .is_some_and(|row| self.is_named(row, &task.id))
            });
            own.map(|part| &part.says)
        })
    }

    /// Whether `named`, as a row of the task `of` names one, is its row.
    fn is_named(&self, named: &str, of: &str) -> bool {
        let (task, row) = named.split_once('/').unwrap_or((of, named));
        task == self.task.id && row == self.row.id()
    }

    /// Refuses `named` where it is no open row, or the one that ends.
    fn has_it_now(&self, named: &str) -> Result<(), Refusal> {
        let (task, row) = named.split_once('/').unwrap_or((&self.task.id, named));
        let own = self.is_named(named, &self.task.id);
        let open = task.parse::<TaskId>().is_ok()
            && self
                .plans
                .rows(task)
                .iter()
                .any(|one| one.id() == row && one.open());
        if open && !own {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "{named} is no other open row that could have a sentence of row {}: add it with `co plan` first, or say \
             `{DONE}`.",
            self.row.id()
        )))
    }
}
