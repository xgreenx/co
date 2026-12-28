//! What a look saw of each part of its row, by the numbers that the parts are shown with.

use std::{
    fmt,
    str::FromStr,
};

use co_core::{
    Found,
    PartSeen,
    Refusal,
};
use co_store::{
    Row,
    task::{
        LastLook,
        Task,
    },
};
use thiserror::Error;

use crate::finish::whole::{
    NoNumbers,
    Numbers,
};

/// What a member saw of some parts of a row: `1,3-5=both rows show`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenPart {
    numbers: Numbers,
    saw: String,
}

/// A text that says of no part what was seen.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} says of no part what was seen: `1,3-5=<what it showed>`")]
pub struct SeenPartError(String);

impl FromStr for SeenPart {
    type Err = SeenPartError;

    fn from_str(text: &str) -> Result<SeenPart, SeenPartError> {
        let refused = || SeenPartError(text.to_owned());
        let (numbers, saw) = text.split_once('=').ok_or_else(refused)?;
        let saw = saw.trim();
        if saw.is_empty() {
            return Err(refused());
        }
        Ok(SeenPart {
            numbers: numbers.parse().map_err(|NoNumbers| refused())?,
            saw: saw.to_owned(),
        })
    }
}

/// What whoever looked saw, all in all and of each part of the row.
#[derive(Clone, Debug)]
pub struct Saw {
    /// What it came to.
    pub found: Found,
    /// What was seen of each part; none where nobody is asked, as of a row that changes no program.
    pub parts: Option<Vec<SeenPart>>,
}

impl From<Found> for Saw {
    fn from(found: Found) -> Saw {
        Saw { found, parts: None }
    }
}

/// The parts of a row at the end of a look, by number.
pub(crate) struct Parts {
    /// Each part, with what an earlier holder of the look or this one saw of it.
    all: Vec<(String, Option<String>)>,
    /// What this one said.
    pub(crate) told: Vec<PartSeen>,
}

impl Parts {
    /// Those of `row` of `task`, whose `look` is open, by what was `told` of them now. Refused where one is not there, or is
    /// answered for twice.
    pub(crate) fn of(
        task: &Task,
        row: &Row,
        look: &LastLook,
        told: &[SeenPart],
    ) -> Result<Parts, Refusal> {
        let before = |says: &str| {
            let seen = look.seen.iter().find(|part| part.says == says);
            seen.map(|part| part.saw.clone())
        };
        let mut all: Vec<(String, Option<String>)> = task
            .looked_parts(row)
            .into_iter()
            .map(|says| (before(&says), says))
            .map(|(saw, says)| (says, saw))
            .collect();
        let count = all.len();
        let mut now: Vec<PartSeen> = Vec::new();
        for part in told {
            for &number in &part.numbers.0 {
                let Some((says, saw)) = all.get_mut(number - 1) else {
                    return Err(Refusal::new(format!(
                        "row {} of {} has no part {number}: there are {count}.",
                        row.id(),
                        task.id
                    )));
                };
                if now.iter().any(|one| one.says == *says) {
                    return Err(Refusal::new(format!(
                        "--seen answers twice for part {number}."
                    )));
                }
                *saw = Some(part.saw.clone());
                now.push(PartSeen {
                    says: says.clone(),
                    saw: part.saw.clone(),
                });
            }
        }
        Ok(Parts { all, told: now })
    }

    /// The parts that nobody saw yet, by number.
    pub(crate) fn unseen(&self) -> impl Iterator<Item = (usize, &str)> {
        let all = (1..).zip(&self.all);
        all.filter(|(_, (_, saw))| saw.is_none())
            .map(|(number, (says, _))| (number, says.as_str()))
    }

    /// What each part showed, and those that nothing is said of. Where one alone is left and nothing is told of it, what the
    /// member `said` of the row is of that one; a row of one part has no more to say than that.
    pub(crate) fn ends(self, said: &str) -> (Vec<PartSeen>, Vec<String>) {
        let unseen = self.unseen().count();
        if self.all.len() == 1 && unseen == 1 {
            return (Vec::new(), Vec::new());
        }
        let rest = (unseen == 1 && self.told.is_empty()).then_some(said);
        let (mut shown, mut unsaid) = (Vec::new(), Vec::new());
        for (says, saw) in self.all {
            match saw.or_else(|| rest.map(str::to_owned)) {
                Some(saw) => shown.push(PartSeen { says, saw }),
                None => unsaid.push(says),
            }
        }
        (shown, unsaid)
    }
}

/// The unseen ones with their numbers, a line each; nothing of a row of one part.
impl fmt::Display for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.all.len() < 2 {
            return Ok(());
        }
        for (number, says) in self.unseen() {
            writeln!(f, "{number}. {says}")?;
        }
        Ok(())
    }
}
