//! Which row of its sender's an ask is about, told once as it is sent.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::Refusal;
use co_ledger::decisions::OrderWords;
use co_messages::msg::acted::{
    AskedAct,
    Named,
};
use co_store::{
    order::Subtask,
    raised::TaskQuestions,
    store::ReadStore,
    task::Tasks as _,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    last_row::{
        Board,
        Open,
    },
};

/// The row of its sender's that waits for the answer to an ask, as far as the ask tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskedRow {
    /// This one.
    One(Subtask),
    /// One of these that the sender holds, and nothing tells which.
    OneOf(BTreeSet<Subtask>),
    /// The sender holds none.
    NoneHeld,
    /// An act of the ask names this row, and no plan has it.
    Unplanned(Subtask),
}

impl AskedRow {
    /// The row, where one is told.
    pub fn told(&self) -> Option<&Subtask> {
        match self {
            AskedRow::One(row) => Some(row),
            AskedRow::OneOf(_) | AskedRow::NoneHeld | AskedRow::Unplanned(_) => None,
        }
    }
}

/// `rows` as a list.
fn listed(rows: &BTreeSet<Subtask>) -> String {
    let rows: Vec<String> = rows.iter().map(ToString::to_string).collect();
    rows.join(", ")
}

/// The line under the send; empty for a sender without a row.
impl fmt::Display for AskedRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AskedRow::One(row) => writeln!(
                f,
                "{row} waits for the answer: `co take` gives you another row meanwhile"
            ),
            AskedRow::OneOf(rows) => writeln!(
                f,
                "it does not tell which of your rows waits for the answer ({}), so `co take` gives you no other for it: \
                 `--row <task>/<row>` tells it",
                listed(rows)
            ),
            AskedRow::NoneHeld | AskedRow::Unplanned(_) => Ok(()),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether the plan of its task has `row`, ended or not.
    fn is_planned(&self, row: &Subtask) -> Result<bool, CompanyError> {
        let store = self.store.as_ref();
        if !store
            .tasks()?
            .iter()
            .any(|task| task.id == row.task.as_str())
        {
            return Ok(false);
        }
        let plan = store.plan(row.task.as_str())?;
        Ok(plan.every().iter().any(|planned| planned.id() == row.row))
    }

    /// The row that an ask of the caller's for `acts` with `text` is about: `said`, which is one of its own; else the one
    /// of its own that an act names; else the one that a request there is for; else the text's, in the same order; else the
    /// only one it holds. Two of one kind leave it open. A row of an act that no plan has is told before all of these.
    pub fn asked_row(
        &self,
        said: Option<Subtask>,
        acts: &[AskedAct],
        text: &str,
    ) -> Result<AskedRow, CompanyError> {
        for act in acts {
            if let Named::Row(row) = act.on()
                && !self.is_planned(&row)?
            {
                return Ok(AskedRow::Unplanned(row));
            }
        }
        let roster = self.staff()?;
        let member = roster.by_session(&self.session.id);
        let store = self.store.as_ref();
        // Which rows a member holds hangs on no question, so the daemon is asked for none.
        let word = OrderWords::read(
            self.config.routing.asks_word,
            self.build,
            store,
            store.now(),
        )?;
        let board = Board::of(
            self.crew(&roster),
            Open::of(store)?,
            |id| store.plan(id),
            &TaskQuestions::default(),
            &word,
        )?;
        let held: BTreeSet<Subtask> =
            member.map(|member| board.held(member)).unwrap_or_default();
        if let Some(said) = said {
            return match (held.contains(&said), held.is_empty()) {
                (true, _) => Ok(AskedRow::One(said)),
                (false, true) => Err(Refusal::new(format!(
                    "{said} is no row of yours: you hold none."
                ))
                .into()),
                (false, false) => Err(Refusal::new(format!(
                    "{said} is no row of yours: you hold {}.",
                    listed(&held)
                ))
                .into()),
            };
        }
        let own = |names: BTreeSet<Named>| {
            let (mut named, mut requested) = (BTreeSet::new(), BTreeSet::new());
            for one in names {
                match one {
                    Named::Row(row) if held.contains(&row) => {
                        named.insert(row);
                    }
                    Named::Row(_) => {}
                    Named::Request(change) => {
                        let of = held.iter().filter(|row| board.links(row, &change));
                        requested.extend(of.cloned());
                    }
                }
            }
            [named, requested]
        };
        let asked = own(acts.iter().map(AskedAct::on).collect());
        let told = asked
            .into_iter()
            .chain(own(Named::in_text(text)))
            .chain([held.clone()])
            .find(|rows| !rows.is_empty())
            .unwrap_or_default();
        let mut rows = told.iter();
        Ok(match (rows.next(), rows.next()) {
            (None, _) => AskedRow::NoneHeld,
            (Some(row), None) => AskedRow::One(row.clone()),
            (Some(_), Some(_)) => AskedRow::OneOf(told),
        })
    }
}
