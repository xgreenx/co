//! The notices of a pause and of its end to the task's members and the managers, each told once.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

use co_core::company::OWNER;
use co_core::{Body, Clock, MANAGER, Refusal, Whole as _, WordId};
use co_store::task::Task;

use super::Said;
use crate::envelope::SentTo;
use crate::members::Staff;
use crate::messages::WatcherNotice;
use crate::messages::record::Wake;
use crate::messages::room::Room;

/// Tells who works in a task that the owner paused it, or let it go on.
pub struct PauseNotices {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, and which of them manage.
    pub staff: Arc<dyn Staff>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// One word at a time: nothing else logs these texts, so the log's answer stays true until the post.
    pub turn: Mutex<()>,
}

/// What a word did to a task's pause.
struct Turned<'t> {
    task: &'t Task,
    word: WordId,
    /// Whether it paused the task, not ended its pause.
    paused: bool,
}

impl PauseNotices {
    /// Tells the members of `task` and the managers what `said` did to its pause, but who heard it already; none for a
    /// word that did nothing to it.
    pub fn tell(&self, said: &Said, task: &Task) -> Result<Option<SentTo>, Refusal> {
        let Some(turned) = Turned::by(said.id, task) else {
            return Ok(None);
        };
        let text = turned.text();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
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
        let managers = directory.roles.get(MANAGER).into_iter().flatten();
        let working: BTreeSet<&String> = directory.roles.values().flatten().collect();
        let members = task.members.keys().filter(|member| working.contains(member));
        let hear: BTreeSet<&String> = managers.chain(members).filter(|m| !heard.contains(*m)).collect();
        if hear.is_empty() {
            return Ok(None);
        }
        let notice = WatcherNotice {
            address: format!("the members of {}", task.id),
            to: hear.into_iter().cloned().collect(),
            text,
            at: self.clock.now().into(),
            wake: Wake::Now,
        };
        let posted = notice.post(&self.room, directory);
        drop(turn);
        Ok(Some(posted?))
    }
}

impl<'t> Turned<'t> {
    /// What `word` did to the pause of `task`; none where it did nothing to it.
    fn by(word: WordId, task: &'t Task) -> Option<Turned<'t>> {
        task.events.iter().find_map(|event| match &event.body {
            Body::Paused(paused) if paused.word == word => Some(Turned {
                task,
                word,
                paused: true,
            }),
            Body::Resumed(resumed) if resumed.word == word => Some(Turned {
                task,
                word,
                paused: false,
            }),
            _ => None,
        })
    }

    /// The text every member hears.
    fn text(&self) -> String {
        let (task, word) = (&self.task.id, self.word);
        match self.paused {
            true => format!(
                "{OWNER} paused {task} ({word}): nobody starts anything new in it until {OWNER} lets it go on. What runs \
                 goes on to its end, its reviews and merges too."
            ),
            false => format!("{OWNER} lets {task} go on ({word}): its rows can be taken again."),
        }
    }
}
