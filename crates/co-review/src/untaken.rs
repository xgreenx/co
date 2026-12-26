//! The free rows that members heard of and nobody took.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    PieceNamed,
    Refusal,
    TaskId,
};
use co_store::{
    Row,
    roster::Roster,
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::{
    company::{
        Company,
        CompanyError,
        NotOne as _,
    },
    next_piece::OFFERED,
};

/// A free row that somebody heard of since its last take, by its newest offer to all.
#[derive(Clone, Debug)]
pub struct Untaken {
    /// Its task.
    pub task: Arc<Task>,
    /// The row.
    pub row: Row,
    /// When the first one heard of that offer.
    pub since: Timestamp,
    /// When the last one heard of it who gave no reason for leaving the row; `since` where each of them gave one.
    pub asked: Timestamp,
    /// The sessions of those who heard, each with why it leaves the row to others, where it said so.
    pub heard: BTreeMap<String, Option<String>>,
}

/// A free row that a member hears of.
#[derive(Clone, Debug)]
pub struct OfferedRow {
    /// The row's task.
    pub task: String,
    /// The row.
    pub row: String,
    /// The member's session.
    pub member: String,
}

impl Untaken {
    /// When each who may still take it had [`OFFERED`] for that.
    pub fn due(&self) -> Timestamp {
        self.asked.checked_add(OFFERED).unwrap_or(Timestamp::MAX)
    }

    /// `row` of `task` as the task's log tells who heard of it; none where nobody did since its last take.
    fn of(task: &Arc<Task>, row: &Row) -> Option<Untaken> {
        let mut since = None;
        let mut heard: BTreeMap<String, (At, Option<String>)> = BTreeMap::new();
        for event in &task.events {
            match &event.body {
                Body::Taken(taken) if Row::id_of(&taken.row) == row.id() => {
                    since = None;
                    heard.clear();
                }
                Body::PieceNamed(named) if named.row == row.id() => {
                    // Nobody hears of it twice but with an offer to all anew, as when the owner's hold ends.
                    if named.why.is_none() && heard.contains_key(&named.member) {
                        since = None;
                        // Its lines each take their own second.
                        let since = Timestamp::from(event.at) - OFFERED;
                        heard.retain(|_, (at, _)| Timestamp::from(*at) > since);
                    }
                    since.get_or_insert(Timestamp::from(event.at));
                    let (_, why) = heard
                        .entry(named.member.clone())
                        .or_insert((event.at, None));
                    *why = named.why.clone().or(why.take());
                }
                _ => {}
            }
        }
        let since = since?;
        let silent = heard.values().filter(|(_, why)| why.is_none());
        let asked = silent.map(|(at, _)| Timestamp::from(*at)).max();
        Some(Untaken {
            task: Arc::clone(task),
            row: row.clone(),
            since,
            asked: asked.unwrap_or(since),
            heard: heard
                .into_iter()
                .map(|(member, (_, why))| (member, why))
                .collect(),
        })
    }
}

impl Company<'_> {
    /// The free rows that somebody heard of and nobody took since.
    pub fn untaken(&self, roster: &Roster) -> Result<Vec<Untaken>, CompanyError> {
        let board = self.board(roster)?;
        Ok(board
            .vacant()
            .filter_map(|(task, row)| Untaken::of(task, row))
            .collect())
    }

    /// Records that each member of `offers` hears of its row, all in one write, so none of them is named to it again today.
    /// A task that does not read refuses them all.
    pub fn offered(&mut self, offers: &[OfferedRow]) -> Result<(), CompanyError> {
        if offers.is_empty() {
            return Ok(());
        }
        let store = self.store;
        store.write(|write| {
            for OfferedRow { task, row, member } in offers {
                let named = PieceNamed {
                    member: member.clone(),
                    row: row.clone(),
                    why: None,
                };
                self.append(write, task, named.into(), None)?;
            }
            Ok(())
        })
    }

    /// Records `why` the caller leaves the free row of `task` that begins with `words` to others.
    pub fn pass(
        &mut self,
        task: &TaskId,
        words: &[&str],
        why: &str,
    ) -> Result<Row, CompanyError> {
        let member = self.standing(&*self.staff()?)?.session.clone();
        let store = self.store;
        store.write(|write| {
            let named = write.plan(task.as_str())?.named(words);
            let [row] = &named[..] else {
                return Err(task.not_one(words, &named).into());
            };
            if row.free_for().is_none() {
                let refused = format!(
                    "{task} row {} is not free, so nobody asks why you leave it.",
                    row.id()
                );
                return Err(Refusal::new(refused).into());
            }
            let named = PieceNamed {
                member: member.clone(),
                row: row.id().to_owned(),
                why: Some(why.to_owned()),
            };
            self.append(write, task.as_str(), named.into(), None)?;
            Ok(row.clone())
        })
    }
}
