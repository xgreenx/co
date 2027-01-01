//! `co decision tie`: the message behind each decision that was recorded from a copy of the owner's words.

use std::fmt;

use clap::Args;
use co_core::{
    DecisionId,
    Refusal,
    TaskId,
};
use co_ledger::{
    Signature,
    decisions::{
        Decision,
        Ledger,
        Proof,
    },
};
use co_store::store::Write;

use crate::cmd::{
    daemon::chat::Chat,
    ledger::Pen,
};

/// `co decision tie`.
#[derive(Debug, Args)]
pub struct DecisionTie {
    /// Print what it would write, and write nothing.
    #[arg(long)]
    pub dry_run: bool,
}

/// What became of the decisions whose message was looked for.
#[derive(Debug, Default)]
pub struct Tied {
    /// Those that stand on a message now.
    tied: usize,
    /// Those whose words stand in no message of their day, or in several.
    unproven: Vec<DecisionId>,
    /// Those whose message speaks of a task whose texts stay with its members, with that task.
    private: Vec<(DecisionId, TaskId)>,
}

impl DecisionTie {
    /// Ties each decision that no message is known for to the one message of its day in `chat` that holds its words, and
    /// keeps that message, under one store lock, the caller checked as the manager first.
    pub fn run(self, office: &Pen<'_>, chat: &Chat) -> Result<Tied, Refusal> {
        let closed = office.build.closed_tasks().map_err(Refusal::of)?;
        office.store.write(|write| {
            office.managers("the decision ledger belongs")?;
            let by = office.caller()?;
            let ledger = Ledger::of(write)?;
            let unknown =
                |decision: &&Decision| ledger.message_of(decision).1 == Proof::Unknown;
            let history = ledger
                .history()
                .into_iter()
                .rev()
                .map(|(decision, _)| decision);
            let decisions: Vec<&Decision> = history.filter(unknown).collect();
            let asked: Vec<_> = decisions
                .iter()
                .map(|decision| (decision.said.day(), decision.words.as_str()))
                .collect();
            let mut done = Tied::default();
            let mut lines = Vec::new();
            for (decision, message) in decisions.iter().zip(chat.of_days(&asked)?) {
                let Some(message) = message else {
                    done.unproven.push(decision.id);
                    continue;
                };
                let message = message.without_credentials(&office.config.approvals);
                let own = decision.task.as_deref();
                let private = TaskId::named_in(&message.text).find(|named| {
                    Some(named.as_str()) != own && closed.named(named.as_str()).is_some()
                });
                if let Some(task) = private {
                    done.private.push((decision.id, task));
                    continue;
                }
                let signature = Signature {
                    by: &by,
                    at: office.now,
                };
                let mut tied = ledger.tie(decision.id, &message, signature)?;
                // The message stands before the decisions on it, once.
                tied.retain(|line| !lines.contains(line));
                lines.extend(tied);
                done.tied += 1;
            }
            if !self.dry_run {
                write.add_rows(&lines, "decisions tied to their messages")?;
            }
            Ok(done)
        })
    }
}

impl fmt::Display for Tied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} decisions stand on the message that holds their words",
            self.tied
        )?;
        if !self.unproven.is_empty() {
            let ids: Vec<String> =
                self.unproven.iter().map(ToString::to_string).collect();
            writeln!(
                f,
                "{} stay unproven, since no message of their day or more than one holds their words: {}",
                ids.len(),
                ids.join(", ")
            )?;
        }
        for (id, task) in &self.private {
            writeln!(
                f,
                "{id} stays unproven: its message speaks of {task}, whose texts stay with its members"
            )?;
        }
        Ok(())
    }
}
