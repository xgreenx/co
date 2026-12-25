//! Members whose memory still holds a row they ended: each begins an empty conversation before it takes the next one.

use std::collections::BTreeMap;

use co_core::{At, Body, Event, ForWhom, MANAGER, TEAM_LEAD};
use co_store::raised::TaskQuestions;
use co_store::roster::Roster;
use co_store::store::{ReadStore, StoreError};
use co_store::task::{TaskFile, Tasks as _};

use crate::company::{Company, CompanyError};
use crate::last_row::Board;

/// A row that a member finished or let go of. One that its lead gave up is not the lead's own work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedRow {
    /// The id of its task.
    pub task: String,
    /// The row's id.
    pub row: String,
    /// When.
    pub at: At,
}

impl EndedRow {
    /// The row of `task` that the session of `event` ended with it; none where the event ends none.
    fn of(task: &str, event: &Event) -> Option<EndedRow> {
        let row = match &event.body {
            Body::Finished(finished) if finished.dropped.is_none() => &finished.row,
            Body::Left(left) => &left.row,
            _ => return None,
        };
        Some(EndedRow {
            task: task.to_owned(),
            row: row.clone(),
            at: event.at,
        })
    }
}

/// Whose sessions begin an empty conversation once a row of their own has ended.
#[derive(Clone, Copy)]
pub struct FreshStart<'a> {
    /// Whom the company names for it.
    pub served: &'a ForWhom,
    /// The staff.
    pub roster: &'a Roster,
}

impl FreshStart<'_> {
    /// The members that begin an empty conversation before anything new, by session, each with the row it ended last
    /// since its conversation began, as the logs of `store`'s tasks tell. Only those named for it; never a manager or
    /// a team lead, who end rows that others did; and only sessions whose conversation `co` knows: any other could not
    /// be told to begin one.
    pub fn awaiting(&self, store: &ReadStore) -> Result<BTreeMap<String, EndedRow>, StoreError> {
        let FreshStart { served, roster } = *self;
        let members = roster.members().iter().filter(|member| {
            let named = served.serves(&member.name);
            named && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
        });
        let since: BTreeMap<&str, At> = members
            .filter_map(|member| Some((member.session.as_str(), roster.running.get(&member.session)?.since)))
            .collect();
        let mut awaiting: BTreeMap<String, EndedRow> = BTreeMap::new();
        let Some(oldest) = since.values().min() else {
            return Ok(awaiting);
        };
        let listing = store.tasks()?;
        for task in listing.iter() {
            for event in task.events.iter().rev().take_while(|event| event.at > *oldest) {
                if since.get(event.session.as_str()).is_none_or(|since| event.at <= *since) {
                    continue;
                }
                let Some(ended) = EndedRow::of(&task.id, event) else {
                    continue;
                };
                match awaiting.get_mut(&event.session) {
                    Some(last) if last.at >= ended.at => {}
                    Some(last) => *last = ended,
                    None => {
                        awaiting.insert(event.session.clone(), ended);
                    }
                }
            }
        }
        Ok(awaiting)
    }

    /// Those of [`FreshStart::awaiting`] whose memory nothing needs any more: none that still writes a row it took in
    /// the same conversation, which it can work on now and has no open request for. `told` are the questions that rows
    /// wait for.
    pub fn free_to_begin(
        &self,
        store: &ReadStore,
        told: &TaskQuestions,
    ) -> Result<BTreeMap<String, EndedRow>, StoreError> {
        let mut free = self.awaiting(store)?;
        if free.is_empty() {
            return Ok(free);
        }
        let roster = self.roster;
        let plan = |id: &str| store.text(id, TaskFile::Plan);
        let board = Board::of(roster.members(), store.tasks()?, plan, store.now(), told)?;
        free.retain(|session, _| {
            let (Some(member), Some(running)) = (roster.by_session(session), roster.running.get(session)) else {
                return false;
            };
            let mut begun = board.to_start(member).into_iter();
            !begun.any(|row| {
                let take = board.take(&row).filter(|take| take.name == member.name);
                take.is_some_and(|take| take.at > running.since)
            })
        });
        Ok(free)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The members of `roster` that begin an empty conversation before anything new, as [`FreshStart::awaiting`] finds
    /// them with whom the company names for it.
    pub fn awaiting_fresh(&self, roster: &Roster) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        let served = &self.config.routing.fresh_start;
        Ok(FreshStart { served, roster }.awaiting(self.store.as_ref())?)
    }

    /// Those of [`Company::awaiting_fresh`] that can begin it now, as [`FreshStart::free_to_begin`] finds them.
    pub fn free_to_begin(&self, roster: &Roster) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        let (served, store) = (&self.config.routing.fresh_start, self.store.as_ref());
        let told = self.questions_of(&store.tasks()?.tasks)?;
        Ok(FreshStart { served, roster }.free_to_begin(store, &told)?)
    }
}
