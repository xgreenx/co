//! The notices to those at work of what a word of the owner's changed for them, each told once: a pause of a task and
//! its end, the move of a row that somebody has begun, and the member put on a row.

use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    Clock,
    MANAGER,
    Refusal,
    TEAM_LEAD,
    Whole as _,
    WordId,
    company::OWNER,
};
use co_store::{
    Row,
    order::Subtask,
    roster::Directory,
    task::Task,
};

use super::{
    Applied,
    Said,
};
use crate::{
    envelope::SentTo,
    members::Staff,
    messages::{
        WatcherNotice,
        record::Wake,
        room::Room,
    },
};

/// Tells who works in a task that the owner paused it or let it go on, and who works on a row that the owner moved it.
pub struct WorkNotices {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, and which of them manage.
    pub staff: Arc<dyn Staff>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// One word at a time: nothing else logs these texts, so the log's answer stays true until the post.
    pub turn: Mutex<()>,
}

/// What a word changed for those at work.
struct News {
    /// Who hears it, in words.
    address: String,
    /// Their sessions, those that left among them.
    to: BTreeSet<String>,
    text: String,
}

impl WorkNotices {
    /// Tells those it concerns what `said` did, as `applied` has it, but who heard it already; none for a word that
    /// changed nothing for anybody at work.
    pub fn tell(
        &self,
        said: &Said,
        applied: &Applied,
    ) -> Result<Option<SentTo>, Refusal> {
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let news = match applied {
            Applied::Task(task) => News::paused(said.id, task, directory),
            Applied::Row {
                task,
                row: Some(row),
                waiting,
            } => News::moved(said.id, task, row, directory)
                .or_else(|| News::cancelled(said.id, task, row, waiting, directory)),
            Applied::Put(task) => News::put(said.id, task),
            _ => None,
        };
        let Some(News { address, to, text }) = news else {
            return Ok(None);
        };
        let turn = self.turn.lock().whole();
        let told = self
            .room
            .read(|mailroom| mailroom.watcher_lines(said.at))
            .heard()
            .map_err(|e| Refusal::new(format!("the daemon cannot read its log: {e}")))?;
        let heard: HashSet<String> = told
            .into_iter()
            .filter(|(told, _)| told.starts_with(&text))
            .flat_map(|(_, to)| to)
            .collect();
        let working: BTreeSet<&String> = directory.roles.values().flatten().collect();
        let to: Vec<String> = to
            .into_iter()
            .filter(|member| working.contains(member) && !heard.contains(member))
            .collect();
        if to.is_empty() {
            return Ok(None);
        }
        let notice = WatcherNotice {
            address,
            to,
            text,
            at: self.clock.now().into(),
            wake: Wake::Now,
        };
        let posted = notice.post(&self.room, directory);
        drop(turn);
        Ok(Some(posted?))
    }
}

impl News {
    /// What `word` did to the pause of `task`, for its members and the managers; none where it did nothing to it.
    fn paused(word: WordId, task: &Task, directory: &Directory) -> Option<News> {
        let id = &task.id;
        let text = task.events.iter().find_map(|event| match &event.body {
            Body::Paused(paused) if paused.word == word => Some(format!(
                "{OWNER} paused {id} ({word}): nobody starts anything new in it until {OWNER} lets it go on. What runs \
                 goes on to its end, its reviews and merges too."
            )),
            Body::Resumed(resumed) if resumed.word == word => Some(format!(
                "{OWNER} lets {id} go on ({word}): its rows can be taken again."
            )),
            _ => None,
        })?;
        let managers = directory.roles.get(MANAGER).into_iter().flatten();
        Some(News {
            address: format!("the members of {id}"),
            to: managers.chain(task.members.keys()).cloned().collect(),
            text,
        })
    }

    /// Whom `word` put on a row of `task`, for that member, the one who had the row and the team leads of the task.
    fn put(word: WordId, task: &Task) -> Option<News> {
        let (before, taken) =
            task.events
                .iter()
                .enumerate()
                .find_map(|(i, event)| match &event.body {
                    Body::Taken(taken) if taken.word == Some(word) => {
                        Some((&task.events[..i], taken))
                    }
                    _ => None,
                })?;
        let (id, name, row) = (&task.id, &taken.name, &taken.row);
        let holder = before.iter().fold(None, |holder, event| match &event.body {
            Body::Taken(earlier) if earlier.row == *row => Some(earlier),
            Body::Left(left) if left.row == *row => None,
            Body::Unassigned(ended) => {
                holder.filter(|holder| holder.member != ended.member)
            }
            _ => holder,
        });
        let holder = holder.filter(|holder| holder.member != taken.member);
        let over = holder.map(|holder| {
            format!(
                " {} had it: it lets the row go, and tells {name} how far it came.",
                holder.name
            )
        });
        let leads = task.members.iter().filter(|(_, role)| *role == TEAM_LEAD);
        let to = leads
            .map(|(member, _)| member)
            .chain([&taken.member])
            .chain(holder.map(|holder| &holder.member));
        Some(News {
            address: format!("those at work on {row} of {id}"),
            to: to.cloned().collect(),
            text: format!(
                "{OWNER} put {name} on row {row} of {id} ({word}). The plan says so, and {name} goes on with it now.{}",
                over.unwrap_or_default()
            ),
        })
    }

    /// Where `word` moved `row` of `task`, for the member who took it and the team leads of the task; none where nobody
    /// has taken it. The managers read every word themselves.
    fn moved(
        word: WordId,
        task: &Task,
        row: &Row,
        directory: &Directory,
    ) -> Option<News> {
        let take = task.take_of(row)?;
        let to = task.events.iter().find_map(|event| match &event.body {
            Body::RowMoved(moved) if moved.word == Some(word) => Some(moved.to),
            _ => None,
        })?;
        let (id, name) = (&task.id, row.id());
        let text = match to {
            Some(orbit) => {
                format!("{OWNER} moved row {name} of {id} to {orbit} ({word}).")
            }
            None => format!(
                "{OWNER} took back the move of row {name} of {id} ({word}): it stands as its plan has it."
            ),
        };
        let leads = task.members.iter().filter(|(_, role)| *role == TEAM_LEAD);
        let holder = directory.resolve(&take.name).unwrap_or_default();
        Some(News {
            address: format!("those at work on {name} of {id}"),
            to: leads
                .map(|(member, _)| member.clone())
                .chain(holder)
                .collect(),
            text: format!("{text} It stays with {}: a move stops nobody.", take.name),
        })
    }

    /// Whether `word` cancelled `row` of `task`, for which `waiting` wait, or took that back: for the team leads of the task
    /// and the member who took it.
    fn cancelled(
        word: WordId,
        task: &Task,
        row: &Row,
        waiting: &[Subtask],
        directory: &Directory,
    ) -> Option<News> {
        let ends = task.events.iter().find_map(|event| match &event.body {
            Body::RowCancelled(cancelled) if cancelled.word == word => {
                Some(cancelled.state.is_some())
            }
            _ => None,
        })?;
        let (id, name) = (&task.id, row.id());
        let text = match ends {
            true => format!(
                "{OWNER} cancelled row {name} of {id} ({word}): nobody works on it any more."
            ),
            false => format!(
                "{OWNER} took back the cancel of row {name} of {id} ({word}): it goes on as before."
            ),
        };
        let waiting: Vec<String> = waiting.iter().map(ToString::to_string).collect();
        let text = match waiting.is_empty() {
            true => text,
            false => format!(
                "{text} These wait for it and never begin until their `after` names it no more: {}.",
                waiting.join(", ")
            ),
        };
        let leads = task.members.iter().filter(|(_, role)| *role == TEAM_LEAD);
        let holder = task
            .take_of(row)
            .and_then(|take| directory.resolve(&take.name).ok());
        Some(News {
            address: format!("those at work on {name} of {id}"),
            to: leads
                .map(|(member, _)| member.clone())
                .chain(holder.into_iter().flatten())
                .collect(),
            text,
        })
    }
}
