//! `co decision show`: one decision whole, the owner's words beside the line that sums them up.

use std::fmt;

use clap::Args;
use co_core::{
    DecisionId,
    Refusal,
    company::OWNER,
};
use co_ledger::decisions::{
    Decision,
    Hold,
    Ledger,
    Message,
    Moment,
    Proof,
};

use crate::cmd::{
    ledger::Office,
    word::Quoted,
};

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
    /// The message it stands on, where one is known, and how sure it is that the owner typed the words.
    pub said: (Option<&'d Message>, Proof),
    /// Whether it holds; none leaves that line out.
    pub hold: Option<&'d Hold>,
}

impl DecisionShow {
    /// The decision whole, and whether it holds at this moment.
    pub fn run(self, office: &Office<'_>) -> Result<String, Refusal> {
        let ledger = Ledger::of(office.store)?;
        let decision = ledger.recorded(self.id).ok_or_else(|| {
            Refusal::new(format!("{} is no decision of the ledger", self.id))
        })?;
        if let Some(task) = decision.reaches_only() {
            office.shown(&self.id.to_string(), &task.parse()?)?;
        }
        let hold = ledger.hold(decision, &Moment::at(office.store, office.today()));
        let whole = Whole {
            decision,
            said: ledger.message_of(decision),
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
        write!(f, "{}", Quoted(&decision.words))?;
        if let Some(word) = &decision.word {
            writeln!(f, "{} from the page, in whole:", word.id)?;
            write!(f, "{}", Quoted(&word.way.tell(&word.sentence)))?;
        }
        let (message, proof) = self.said;
        writeln!(f, "These words are {proof}.")?;
        if let Some(message) = message {
            writeln!(f, "The whole message of {}, {}:", message.at, message.id)?;
            write!(f, "{}", Quoted(&message.text_in(decision.task.as_deref())))?;
        }
        writeln!(f, "Settles: {}", decision.settles)?;
        for point in decision.points() {
            writeln!(f, "Point {point}")?;
        }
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
