//! What became of the tasks from the chat, as the store tells it, for the threads they were given in.

use co_core::{
    At,
    Body,
    PrState,
    TaskId,
};
use co_review::step::STOPPED;
use co_slack::{
    TaskNews,
    TaskNewsKind,
};
use co_store::task::{
    Step,
    Task,
    Telling,
};

/// Something the store tells of a task from the chat. Its time and what it is tell it from any other: an event's place
/// in the log moves once a co reads a kind that the one before it left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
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
        let kinds = task.events.iter().filter_map(|written| {
            let kind = match &written.body {
                Body::Chatted(_) => TaskNewsKind::Opened { id: id.clone() },
                Body::StepTaken(taken) if taken.step == Step::Done.to_string() => {
                    match taken.note.starts_with(STOPPED) {
                        true => TaskNewsKind::Dropped,
                        false => TaskNewsKind::Done,
                    }
                }
                Body::PrLinked(linked) => TaskNewsKind::RequestOpened {
                    request: task.shown_by(&linked.url)?.clone(),
                },
                Body::PrSettled(settled) if settled.state == PrState::Merged => {
                    TaskNewsKind::RequestMerged {
                        request: task.shown_by(&settled.url)?.clone(),
                    }
                }
                _ => return None,
            };
            // A request linked anew is no news, nor one that GitHub tells of twice.
            if kind.waits_for_release()
                && (task.telling == Some(Telling::KeptBack) || told.contains(&kind))
            {
                return None;
            }
            told.push(kind.clone());
            Some((written.at, kind))
        });
        kinds
            .map(|(at, kind)| Happened {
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
