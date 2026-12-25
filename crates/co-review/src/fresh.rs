//! Members whose memory still holds a row they ended: each begins an empty conversation before it takes the next one.

use std::collections::BTreeMap;

use co_core::{At, Body, Event, MANAGER, TEAM_LEAD};
use co_store::roster::Roster;
use co_store::store::ReadStore;
use co_store::task::Tasks as _;

use crate::company::{Company, CompanyError};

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

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The members of `roster` that begin an empty conversation before anything new, by session, each with the row it
    /// ended last since its conversation began. Only those the company names for it; never a manager or a
    /// team lead, who end rows that others did; and only sessions whose conversation `co` knows: any other could not be
    /// told to begin one.
    pub fn awaiting_fresh(&self, roster: &Roster) -> Result<BTreeMap<String, EndedRow>, CompanyError> {
        let served = roster.members().iter().filter(|member| {
            let named = self.config.routing.fresh_start.serves(&member.name);
            named && ![MANAGER, TEAM_LEAD].contains(&member.role.as_str())
        });
        let since: BTreeMap<&str, At> = served
            .filter_map(|member| Some((member.session.as_str(), roster.running.get(&member.session)?.since)))
            .collect();
        let mut awaiting: BTreeMap<String, EndedRow> = BTreeMap::new();
        let Some(oldest) = since.values().min() else {
            return Ok(awaiting);
        };
        let listing = self.store.as_ref().tasks()?;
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
}
