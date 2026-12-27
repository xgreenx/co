//! `co decision none`: the manager says why a line of the owner's words in a task's intake holds no decision: it only
//! asks, it says yes to a recorded decision, or a rule kept elsewhere holds it. The line stays in `co next` until a
//! second person confirms it with `co decision confirm`.

use std::fmt;

use clap::Args;
use co_core::{
    Refusal,
    company::OWNER,
};
use co_ledger::{
    Signature,
    decisions::{
        Because,
        Ledger,
        Mark,
        Saying,
        Source,
    },
};
use co_messages::envelope::Outgoing;
use co_store::task::Tasks as _;

use crate::cmd::{
    ledger::Pen,
    word::Quoted,
};

/// `co decision none`.
#[derive(Debug, Args)]
pub struct DecisionNone {
    /// The line of a task's intake that quotes the owner: `.tasks/T-0001/intake.md:3`.
    pub source: Source,
    /// Why it holds no decision: `question`, `confirms P-…` or `rule <where>`.
    #[arg(long)]
    pub because: Because,
}

/// A line of the owner's words said to hold no decision.
#[derive(Debug)]
pub struct Called {
    /// The line.
    pub source: Source,
    /// The owner's words on it.
    pub words: String,
    /// The word on it.
    pub mark: Mark,
    /// The owner's words of the decision that it is said to confirm, where the members of its task may read them.
    pub beside: Option<String>,
    /// The sessions of who confirms it: its task's lead, or the other managers where the lead said so or the task has
    /// none.
    pub seconds: Vec<String>,
}

impl fmt::Display for Called {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{}: {}: it holds no decision, once a second person confirms it",
            self.source, self.mark.because
        )
    }
}

impl Called {
    /// What the caller tells each who confirms it: the owner's words, those of the decision they are said to confirm,
    /// and the command.
    pub fn notices(&self) -> Vec<Outgoing> {
        let Called {
            source,
            words,
            mark,
            beside,
            seconds,
        } = self;
        let mut text = format!("{source}, {mark}\n{}", Quoted(words));
        match (beside, &mark.because) {
            (Some(beside), because) => {
                text.push_str(&format!("{because}:\n{}", Quoted(beside)));
            }
            (None, Because::Confirms(id)) => {
                text.push_str(&format!("Read it: `co decision show {id}`.\n"));
            }
            (None, _) => {}
        }
        text.push_str(&format!(
            "Confirm it: `co decision confirm {source}`. Where the line decides something, tell {} what.",
            mark.by
        ));
        seconds
            .iter()
            .map(|second| Outgoing::notice(second, text.clone()))
            .collect()
    }
}

impl DecisionNone {
    /// Records under the store lock, the caller checked as the manager first, why the line holds no decision. Refused
    /// where the line quotes no words of the owner, where a decision cites it, or where the log says so already.
    pub fn run(self, office: &Pen<'_>) -> Result<Called, Refusal> {
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let unquoted = || {
                Refusal::new(format!(
                    "{} is no line of a task's intake that quotes {OWNER}",
                    self.source
                ))
            };
            let (Some(task), Some(cited)) = (self.source.task(), self.source.cited()?)
            else {
                return Err(unquoted());
            };
            let sayings = Saying::all(&write.text_at(cited)?);
            let saying = sayings
                .into_iter()
                .find(|saying| {
                    Source::intake(task, saying.number).as_ref() == Some(&self.source)
                })
                .ok_or_else(unquoted)?;
            let ledger = Ledger::of(write)?;
            let by = office.caller()?;
            let line = ledger.plain(
                self.source.clone(),
                self.because.clone(),
                Signature {
                    by: &by,
                    at: office.now,
                },
            )?;
            write.add_rows(&[line], "a line of the owner's words holds no decision")?;
            let mark = Mark {
                because: self.because.clone(),
                by,
            };
            let seconds = match office.other_lead(Some(task))? {
                Some(lead) => vec![lead],
                None => office.other_managers()?,
            };
            Ok(Called {
                source: self.source.clone(),
                words: saying.words,
                beside: ledger
                    .beside(&mark, task)
                    .map(|decision| decision.words.clone()),
                mark,
                seconds,
            })
        })
    }
}
