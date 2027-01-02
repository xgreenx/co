//! `co decision confirm`: a second person confirms that a decision of the owner's asks for nothing to be built, or
//! that a line of the owner's words holds no decision. The task's lead confirms what a manager said, a manager what the lead said; nobody confirms their own word.

use std::{
    fmt,
    str::FromStr,
};

use clap::Args;
use co_core::{
    DecisionId,
    MANAGER,
    Refusal,
};
use co_ledger::{
    Signature,
    decisions::{
        Ledger,
        Source,
    },
};
use co_store::{
    called::called,
    roster::Directory,
    task::Tasks as _,
};
use thiserror::Error;

use crate::cmd::ledger::Pen;

/// `co decision confirm`.
#[derive(Debug, Args)]
pub struct DecisionConfirm {
    /// The decision, P-…, or the line of a task's intake, `.tasks/T-0001/intake.md:3`.
    #[arg(value_name = "P-… or line")]
    pub what: ToConfirm,
}

/// What waits for a second person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToConfirm {
    /// A decision said to ask for nothing to be built.
    Decision(DecisionId),
    /// A line of the owner's words said to hold no decision.
    Line(Source),
}

/// A text that is neither a decision nor a line of a file.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is neither a decision, P-…, nor a line, `.tasks/T-0001/intake.md:3`")]
pub struct ToConfirmError(String);

impl FromStr for ToConfirm {
    type Err = ToConfirmError;

    fn from_str(text: &str) -> Result<ToConfirm, ToConfirmError> {
        if let Ok(id) = text.parse() {
            return Ok(ToConfirm::Decision(id));
        }
        text.parse()
            .map(ToConfirm::Line)
            .map_err(|_| ToConfirmError(text.to_owned()))
    }
}

impl fmt::Display for ToConfirm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToConfirm::Decision(id) => id.fmt(f),
            ToConfirm::Line(source) => source.fmt(f),
        }
    }
}

/// One person's word, which waits for a second.
struct Word<'l> {
    /// The task it was said in; none where a decision names none.
    task: Option<&'l str>,
    /// Who said it; none in a line older than the recorder.
    by: Option<&'l str>,
    /// What was said.
    claim: String,
    /// What to do where it is wrong.
    otherwise: String,
}

impl Word<'_> {
    /// The name of the caller, who is the second person: the task's lead, or a manager where the lead said it or the
    /// task has none. Refused for any other.
    fn second(&self, office: &Pen<'_>) -> Result<String, Refusal> {
        let directory = Directory::load(office.store)?;
        let me = directory.member(office.session);
        let by = me.map_or(office.session.id.as_str(), |me| directory.label(me));
        let lead = match self.task {
            Some(task) => {
                let gone = office.gone()?;
                office.store.load(task)?.lead(&gone).map(str::to_owned)
            }
            None => None,
        };
        let manager = called(MANAGER).to_string();
        let said = self.by.unwrap_or(&manager);
        let other_lead = lead.as_deref().filter(|lead| said != directory.label(lead));
        let (second, whom) = match other_lead {
            Some(lead) => (me == Some(lead), directory.label(lead)),
            None => {
                let manages = me.is_some_and(|me| {
                    let managers = directory.roles.get(MANAGER);
                    managers.is_some_and(|all| all.contains(me))
                });
                let another = self.by.is_some_and(|said| said != by);
                (manages && another, manager.as_str())
            }
        };
        match second {
            true => Ok(by.to_owned()),
            false => Err(Refusal::new(format!(
                "{} on the word of {said}; a second person confirms it: {whom}, {}",
                self.claim, self.otherwise
            ))),
        }
    }
}

impl DecisionConfirm {
    /// Records under the store lock that the caller confirms it. Refused where it waits for no confirmation, or where
    /// the caller is not the second person it waits for.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
        office.store.write(|write| {
            let ledger = Ledger::of(write)?;
            let what = &self.what;
            let word = match what {
                ToConfirm::Decision(id) => Word {
                    by: ledger.said_nothing(*id)?,
                    task: ledger
                        .recorded(*id)
                        .and_then(|decision| decision.task.as_deref()),
                    claim: format!("{id} asks for nothing to be built"),
                    otherwise: format!(
                        "with `co decision confirm {id}`. Where it asks for something: `co decision work {id} \
                         --features <file>`"
                    ),
                },
                ToConfirm::Line(source) => {
                    let mark = ledger.waiting(source)?;
                    Word {
                        by: Some(&mark.by),
                        task: source.task(),
                        claim: format!("{source} holds no decision"),
                        otherwise: format!(
                            "with `co decision confirm {source}`. Where it decides something, tell {} what",
                            mark.by
                        ),
                    }
                }
            };
            let by = word.second(office)?;
            let signature = Signature {
                by: &by,
                at: office.now,
            };
            let (row, why, done) = match what {
                ToConfirm::Decision(id) => (
                    ledger.confirm(*id, signature)?,
                    "a decision asks for nothing, confirmed",
                    "it asks for nothing to be built",
                ),
                ToConfirm::Line(source) => (
                    ledger.agree(source, signature)?,
                    "a line of the owner's words holds no decision, confirmed",
                    "it holds no decision",
                ),
            };
            write.add_rows(&[row], why)?;
            let order = match what {
                ToConfirm::Decision(id) => ledger.recorded(*id),
                ToConfirm::Line(_) => None,
            };
            let reader = office.reads()?;
            let places: String = order.map_or_else(String::new, |order| {
                let typed = ledger.typed_for(order, &*write, &reader);
                let places = ledger.words_on(order.id);
                let places = places.flat_map(|word| word.without_work(&typed));
                places.map(|place| format!("{place}\n")).collect()
            });
            Ok(format!("{what}: confirmed: {done}\n{places}"))
        })
    }
}
