//! `co decision none`: the manager says why a line of the owner's words in a task's intake holds no decision: it only
//! asks, it says yes to a recorded decision, or a rule kept elsewhere holds it. `co next` lists every other line that no
//! decision holds.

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
        Saying,
        Source,
    },
};
use co_store::task::Tasks as _;

use crate::cmd::ledger::Pen;

/// `co decision none`.
#[derive(Debug, Args)]
pub struct DecisionNone {
    /// The line of a task's intake that quotes the owner: `.tasks/T-0001/intake.md:3`.
    pub source: Source,
    /// Why it holds no decision: `question`, `confirms P-…` or `rule <where>`.
    #[arg(long)]
    pub because: Because,
}

impl DecisionNone {
    /// Records under the store lock, the caller checked as the manager first, why the line holds no decision. Refused
    /// where the line quotes no words of the owner, where a decision cites it, or where the log says so already.
    pub fn run(self, office: &Pen<'_>) -> Result<String, Refusal> {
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
            let quotes = sayings.iter().any(|saying| {
                Source::intake(task, saying.number).as_ref() == Some(&self.source)
            });
            if !quotes {
                return Err(unquoted());
            }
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
            Ok(format!(
                "{}: {}: it holds no decision\n",
                self.source, self.because
            ))
        })
    }
}
