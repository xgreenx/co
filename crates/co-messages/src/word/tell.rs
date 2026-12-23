//! The notices of a pause and of its end to the task's members and the managers, each told once.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use co_core::company::OWNER;
use co_core::{Body, Clock, MANAGER, Plan, Refusal, TEAM_LEAD, WordId};
use co_store::store::Store;
use co_store::task::{Task, TaskFile, Tasks as _};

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
    /// The tasks.
    pub store: Arc<Store>,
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
    /// word that did nothing to it. At its end the managers and the task's team leads also hear which rows are free:
    /// nobody was offered one that was freed meanwhile.
    pub fn tell(&self, said: &Said, task: &Task) -> Result<Vec<SentTo>, Refusal> {
        let Some(turned) = Turned::by(said.id, task) else {
            return Ok(Vec::new());
        };
        let text = turned.text();
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        // The whole log is read outside the mailroom's lock: the read takes seconds, which every send would wait out.
        let told = self
            .room
            .read(|mailroom| mailroom.written())
            .told(said.at)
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
        let (leads, others): (Vec<&String>, Vec<&String>) = hear.into_iter().partition(|member| {
            let manages = directory
                .roles
                .get(MANAGER)
                .is_some_and(|roles| roles.contains(*member));
            manages || task.members.get(*member).is_some_and(|role| role == TEAM_LEAD)
        });
        let free = match turned.paused {
            true => None,
            false => self.free(task)?,
        };
        let with_rows = free.map_or_else(|| text.clone(), |free| format!("{text} {free}"));
        let mut sent = Vec::new();
        for (to, text) in [(leads, with_rows), (others, text)] {
            if to.is_empty() {
                continue;
            }
            let notice = WatcherNotice {
                address: format!("the members of {}", task.id),
                to: to.into_iter().cloned().collect(),
                text,
                at: self.clock.now().into(),
                wake: Wake::Now,
            };
            let posted = notice.post(&self.room, directory);
            sent.push(posted.map_err(|e| Refusal::new(e.to_string()))?);
        }
        drop(turn);
        Ok(sent)
    }

    /// The free rows of `task`, as its leads hear them; none where it has none.
    fn free(&self, task: &Task) -> Result<Option<String>, Refusal> {
        let path = format!("{}/{}", task.id, TaskFile::Plan);
        let plan = self.store.read(&path).map_err(|e| Refusal::new(e.to_string()))?;
        let plan = Plan::from(String::from_utf8_lossy(&plan.unwrap_or_default()).as_ref());
        let rows = plan.rows();
        let free: Vec<&str> = rows
            .iter()
            .filter(|row| row.free_for().is_some())
            .map(|row| row.id())
            .collect();
        Ok((!free.is_empty()).then(|| {
            format!(
                "Free in it: {}. Nobody was offered a row that was freed meanwhile: please send each to a member who \
                 can take it.",
                free.join(", ")
            )
        }))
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
