//! A free row goes to one resting member, and from there to the next as that member's turn ends without a take.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use co_core::PieceNamed;
use co_core::daemon::Route;
use co_store::Row;
use co_store::roster::{Member, Roster};
use co_store::task::Task;
use jiff::Timestamp;

use crate::company::{Company, CompanyError};
use crate::next_piece::NAMED;

/// `turn.over`: the caller's turn is over, and nothing keeps it going.
pub struct OverRoute;

impl Route for OverRoute {
    const NAME: &'static str = "turn.over";
    type Ask = ();
    type Answer = ();
}

/// A free row that the last member who heard of it did not take.
pub struct PassedOn {
    /// Its task.
    pub task: Arc<Task>,
    /// The row.
    pub row: Row,
    /// The sessions of the members who heard of it today.
    pub heard: BTreeSet<String>,
}

impl Company<'_> {
    /// When each member last heard of a piece today, by its session.
    pub fn last_heard(&self, roster: &Roster) -> Result<BTreeMap<String, Timestamp>, CompanyError> {
        let now = self.store.reading().now();
        let board = self.board(roster, now)?;
        let named = board.named(now.checked_sub(NAMED).unwrap_or(Timestamp::MIN));
        Ok(named.into_iter().map(|one| (one.member.to_owned(), one.at)).collect())
    }

    /// The rows free now that `member` heard of today and nobody after it.
    pub fn passed_on(&self, member: &Member, roster: &Roster) -> Result<Vec<PassedOn>, CompanyError> {
        let now = self.store.reading().now();
        let board = self.board(roster, now)?;
        let named = board.named(now.checked_sub(NAMED).unwrap_or(Timestamp::MIN));
        let passed = board.vacant().filter_map(|(task, row)| {
            let of_it = named.iter().filter(|one| one.task == task.id && one.row == row.id());
            let heard: Vec<&str> = of_it.map(|one| one.member).collect();
            (heard.last() == Some(&member.session.as_str())).then(|| PassedOn {
                task: Arc::clone(task),
                row: row.clone(),
                heard: heard.into_iter().map(str::to_owned).collect(),
            })
        });
        Ok(passed.collect())
    }

    /// Records that `member` hears of `rows` of `task`, so none of them is named to it again today.
    pub fn offered(&mut self, member: &Member, task: &str, rows: &[&Row]) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            rows.iter().try_for_each(|row| {
                let named = PieceNamed {
                    member: member.session.clone(),
                    row: row.id().to_owned(),
                };
                self.append(write, task, named.into(), None).map(drop)
            })
        })
    }
}
