//! A free row goes to one resting member, and from there to the next as that member's turn ends without a take, or some
//! minutes after it heard.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use co_core::PieceNamed;
use co_core::daemon::Route;
use co_store::Row;
use co_store::roster::{Member, Roster};
use co_store::task::Task;
use jiff::Timestamp;

use crate::company::{Company, CompanyError};
use crate::next_piece::{NAMED, OFFERED};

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

/// The last member who heard of a row.
struct LastHeard {
    /// Its session.
    member: String,
    /// When it heard.
    at: Timestamp,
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
        let heard = self.heard_of(roster, self.store.reading().now())?;
        let of_member = heard.into_iter().filter(|(_, last)| last.member == member.session);
        Ok(of_member.map(|(row, _)| row).collect())
    }

    /// The rows free at `now` that nobody took in the [`OFFERED`] after somebody last heard of them, and when the next
    /// ones will be; none where nobody heard of another free one.
    pub fn overdue(&self, roster: &Roster, now: Timestamp) -> Result<(Vec<PassedOn>, Option<Timestamp>), CompanyError> {
        let due = |last: &LastHeard| last.at.checked_add(OFFERED).unwrap_or(Timestamp::MAX);
        let heard = self.heard_of(roster, now)?;
        let (over, waits): (Vec<_>, Vec<_>) = heard.into_iter().partition(|(_, last)| due(last) <= now);
        let next = waits.iter().map(|(_, last)| due(last)).min();
        Ok((over.into_iter().map(|(row, _)| row).collect(), next))
    }

    /// The rows free at `now` that somebody heard of today, each with the last one who did.
    fn heard_of(&self, roster: &Roster, now: Timestamp) -> Result<Vec<(PassedOn, LastHeard)>, CompanyError> {
        let board = self.board(roster, now)?;
        let named = board.named(now.checked_sub(NAMED).unwrap_or(Timestamp::MIN));
        let heard = board.vacant().filter_map(|(task, row)| {
            let of_it = named.iter().filter(|one| one.task == task.id && one.row == row.id());
            let last = of_it.clone().next_back()?;
            let last = LastHeard {
                member: last.member.to_owned(),
                at: last.at,
            };
            let row = PassedOn {
                task: Arc::clone(task),
                row: row.clone(),
                heard: of_it.map(|one| one.member.to_owned()).collect(),
            };
            Some((row, last))
        });
        Ok(heard.collect())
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
