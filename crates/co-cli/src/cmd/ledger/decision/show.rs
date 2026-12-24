//! `co decision show`: one decision whole, the owner's words beside the line that sums them up.

use std::fmt;

use clap::Args;
use co_core::company::OWNER;
use co_core::{DecisionId, EveryLine as _, Refusal, WrittenOut};
use co_ledger::decisions::{self, Decision, Hold, Ledger, Moment};

use crate::cmd::ledger::{LedgerError, Office};

/// `co decision show`.
#[derive(Debug, Args)]
pub struct DecisionShow {
    /// P-….
    pub id: DecisionId,
}

/// A decision as it prints whole.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Whole<'d> {
    /// The decision.
    pub decision: &'d Decision,
    /// Whether it holds; none leaves that line out.
    pub hold: Option<&'d Hold>,
}

impl DecisionShow {
    /// The decision whole, and whether it holds at this moment.
    pub fn run(self, office: &Office<'_>) -> Result<String, LedgerError> {
        let ledger = office.store.read_log(decisions::LOG.folder)?.parse::<Ledger>()?;
        let decision = ledger
            .recorded(self.id)
            .ok_or_else(|| Refusal::new(format!("{} is no decision of the ledger", self.id)))?;
        if let Some(task) = decision.reaches_only() {
            office.shown(&self.id.to_string(), task)?;
        }
        let hold = ledger.hold(decision, &Moment::at(office.store, office.today()));
        let whole = Whole {
            decision,
            hold: Some(&hold),
        };
        Ok(whole.to_string())
    }
}

impl fmt::Display for Whole<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let decision = self.decision;
        let task = decision.task.as_deref().unwrap_or("no task");
        writeln!(
            f,
            "{} {}, {task}, {}",
            decision.id,
            decision.said.short(),
            decision.source
        )?;
        writeln!(f, "{OWNER}'s words:")?;
        for line in decision.words.lines() {
            writeln!(f, "> {line}")?;
        }
        if let Some(word) = &decision.word {
            writeln!(f, "{} from the page, in whole:", word.id)?;
            for line in word.way.tell(&word.sentence).every_line() {
                writeln!(f, "> {}", WrittenOut(line))?;
            }
        }
        writeln!(f, "Settles: {}", decision.settles)?;
        if let Some(keeps) = &decision.keeps {
            writeln!(f, "Keeps for {OWNER}: {keeps}")?;
        }
        if let Some(reach) = &decision.reach {
            writeln!(f, "For: {}", reach.level())?;
            writeln!(f, "Ends: {}", reach.ends())?;
        }
        match self.hold {
            Some(Hold::Holds) => writeln!(f, "It holds."),
            Some(Hold::Over(why)) => writeln!(f, "It is over: {why}."),
            Some(Hold::Unsorted) => writeln!(f, "Nobody has sorted it yet."),
            None => Ok(()),
        }
    }
}
