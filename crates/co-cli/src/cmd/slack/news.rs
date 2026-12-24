//! What became of the tasks from the chat, as the store tells it, for the threads they were given in.

use co_core::{At, Body, PrState, StepTaken, TaskId};
use co_review::step::STOPPED;
use co_slack::{TaskNews, TaskNewsKind};
use co_store::task::{Step, Task, Telling};
use serde::{Deserialize, Serialize};

/// Where the store tells of something: its task, and the place of the event in the task's log, which only grows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The task.
    pub task: TaskId,
    /// The event's place.
    pub event: usize,
}

/// Something the store tells of a task from the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// Where it stands.
    pub place: Place,
    /// When it happened.
    pub at: At,
    /// What it is.
    pub news: TaskNews,
}

impl Happened {
    /// All that `task`'s thread may hear, the oldest first; nothing of a task that no chat gave. Of a task kept back it
    /// hears no pull request.
    pub fn all(task: &Task) -> Vec<Happened> {
        let (Some(chatted), Ok(id)) = (&task.chatted, task.id.parse::<TaskId>()) else {
            return Vec::new();
        };
        let mut told: Vec<TaskNewsKind> = Vec::new();
        let kinds = task.events.iter().enumerate().filter_map(|(event, written)| {
            let kind = match &written.body {
                Body::Chatted(_) => TaskNewsKind::Opened { id: id.clone() },
                Body::StepTaken(StepTaken { step, note }) if *step == Step::Done.to_string() => {
                    match note.starts_with(STOPPED) {
                        true => TaskNewsKind::Dropped,
                        false => TaskNewsKind::Done,
                    }
                }
                Body::PrLinked(linked) => TaskNewsKind::RequestOpened {
                    request: linked.url.parse().ok()?,
                },
                Body::PrSettled(settled) if settled.state == PrState::Merged => TaskNewsKind::RequestMerged {
                    request: settled.url.parse().ok()?,
                },
                _ => return None,
            };
            let of_request = matches!(
                kind,
                TaskNewsKind::RequestOpened { .. } | TaskNewsKind::RequestMerged { .. }
            );
            // A request linked anew is no news, nor one that GitHub tells of twice.
            if of_request && (task.telling == Some(Telling::KeptBack) || told.contains(&kind)) {
                return None;
            }
            told.push(kind.clone());
            Some((event, written.at, kind))
        });
        kinds
            .map(|(event, at, kind)| Happened {
                place: Place {
                    task: id.clone(),
                    event,
                },
                at,
                news: TaskNews {
                    thread: chatted.thread.clone(),
                    from: chatted.from.clone(),
                    kind,
                },
            })
            .collect()
    }
}
