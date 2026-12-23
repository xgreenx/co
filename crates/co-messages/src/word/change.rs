//! What a word of the owner's changes in a task's log: its orbit, the switch over its merges, its pause, and each of
//! them taken back. The line it writes carries the word's number.

use co_core::company::{OWNER, OWNER_WORD};
use co_core::event::{Body, MergesWithoutOwner, Moved, Paused, Resumed, Unplaced};
use co_core::{Refusal, Routing, TaskId, WordId};
use co_github::NoCarry;
use co_store::roster::Session;
use co_store::store::{Store, StoreError, Writer};
use co_store::task::{LoadError, Task};
use thiserror::Error;

use super::{NotSaid, Said, Word, Words};

/// What the owner's words changed in the tasks' logs, and the only writer of such a change.
pub struct Changes<'c> {
    /// The tasks.
    pub store: &'c Store,
    /// The routing, for the triage questions' words.
    pub routing: &'c Routing,
    /// The owner's words, which hold the one an [`Word::Undo`] names.
    pub words: &'c Words,
}

/// Why a word changed nothing.
#[derive(Debug, Error)]
pub enum NotChanged {
    /// The task is closed.
    #[error("{0} is closed")]
    Closed(TaskId),
    /// The word changed nothing that could be taken back.
    #[error("{0} changed nothing: it stood so before")]
    Idle(WordId),
    /// Something else changed the same thing since.
    #[error("{by} changed it after {word}, so {word} can't be taken back; say what you want instead")]
    Since {
        /// The word to take back.
        word: WordId,
        /// Who changed it.
        by: String,
    },
    /// The word to take back is none this can take back.
    #[error(transparent)]
    Word(#[from] NotSaid),
    /// The task does not read, or its log took no line.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The store took nothing.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<NotChanged> for Refusal {
    fn from(error: NotChanged) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// What a word can change in a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thing {
    Orbit,
    Free,
    Pause,
}

impl Thing {
    /// What `word` changes, and in which task; none for a word that changes no task's log.
    fn of(word: &Word) -> Option<(Thing, &TaskId)> {
        match word {
            Word::Orbit { task, .. } => Some((Thing::Orbit, task)),
            Word::Free { task, .. } => Some((Thing::Free, task)),
            Word::Pause { task, .. } => Some((Thing::Pause, task)),
            Word::Answer { .. }
            | Word::Task { .. }
            | Word::Line { .. }
            | Word::Staff { .. }
            | Word::Assign { .. }
            | Word::Stop
            | Word::Later { .. }
            | Word::Quiet { .. }
            | Word::Undo { .. } => None,
        }
    }

    /// What `body` changed, and the word it came from.
    fn changed(body: &Body) -> Option<(Thing, Option<WordId>)> {
        match body {
            Body::Moved(moved) => Some((Thing::Orbit, moved.word)),
            Body::Unplaced(unplaced) => Some((Thing::Orbit, Some(unplaced.word))),
            Body::MergesWithoutOwner(set) => Some((Thing::Free, set.word)),
            Body::Paused(paused) => Some((Thing::Pause, Some(paused.word))),
            Body::Resumed(resumed) => Some((Thing::Pause, Some(resumed.word))),
            _ => None,
        }
    }

    /// The change by which `task` stands again as before the change of `taken`, under the number `word`.
    fn back(self, task: &Task, taken: WordId, word: WordId) -> Result<Body, NotChanged> {
        let mut changes = task.events.iter().rev().filter_map(|event| {
            let (thing, word) = Thing::changed(&event.body)?;
            (thing == self).then_some((event, word))
        });
        let last = changes.next();
        match last {
            Some((_, Some(by))) if by == taken => {}
            Some((event, by)) if task.changed_by(taken) => {
                return Err(NotChanged::Since {
                    word: taken,
                    by: match by {
                        Some(word) => format!("{OWNER} ({word})"),
                        None => {
                            let name = task.names.get(&event.session).filter(|name| !name.is_empty());
                            name.unwrap_or(&event.session).clone()
                        }
                    },
                });
            }
            _ => return Err(NotChanged::Idle(taken)),
        }
        let before = changes.next().map(|(event, _)| &event.body);
        Ok(match self {
            Thing::Orbit => match before {
                Some(Body::Moved(moved)) => Moved {
                    to: moved.to,
                    word: Some(word),
                }
                .into(),
                _ => Unplaced { word }.into(),
            },
            Thing::Free => MergesWithoutOwner {
                on: match before {
                    Some(Body::MergesWithoutOwner(set)) => set.on,
                    _ => Task::MERGES_WITHOUT_OWNER,
                },
                decision: None,
                word: Some(word),
            }
            .into(),
            Thing::Pause => match before {
                Some(Body::Paused(_)) => Paused { word }.into(),
                _ => Resumed { word }.into(),
            },
        })
    }
}

/// The changes the owner's words made in a task.
trait Changed {
    /// Whether the word `word` changed it.
    fn changed_by(&self, word: WordId) -> bool;
}

impl Changed for Task {
    fn changed_by(&self, word: WordId) -> bool {
        let mut words = self.events.iter().filter_map(|event| Thing::changed(&event.body)?.1);
        words.any(|by| by == word)
    }
}

impl Changes<'_> {
    /// Changes what `said` says, and answers the task as it stands then; none for a word that changes no task's log. The
    /// same word again changes nothing more, and a word that says what stands already writes no line. It is refused for a
    /// closed task, and a word to take back also once something else has changed the same thing.
    pub fn apply(&self, said: &Said) -> Result<Option<Task>, NotChanged> {
        let Some(word) = &said.word else { return Ok(None) };
        let undone = match word {
            Word::Undo { word } => Some(self.words.get(*word)?),
            _ => None,
        };
        let names = undone.as_ref().map_or(Some(word), |undone| undone.word.as_ref());
        let Some((thing, id)) = names.and_then(Thing::of) else {
            return Ok(None);
        };
        self.store.write(|write| {
            let task = write.load(&id.to_string())?;
            if task.changed_by(said.id) {
                return Ok(Some(task));
            }
            if !task.open() {
                return Err(NotChanged::Closed(id.clone()));
            }
            let body = match &undone {
                Some(undone) => Some(thing.back(&task, undone.id, said.id)?),
                None => word.body(&task, said.id),
            };
            let Some(body) = body else { return Ok(Some(task)) };
            let writer = Writer {
                session: &Session {
                    id: OWNER_WORD.to_owned(),
                    claude: None,
                },
                routing: self.routing,
                carry: &mut NoCarry,
            };
            Ok(Some(write.append(&task.id, body, writer, None)?))
        })
    }
}

impl Word {
    /// The line it writes in the log of `task`, under its number `word`; none where the task stands so already.
    fn body(&self, task: &Task, word: WordId) -> Option<Body> {
        match self {
            // A move to the orbit it stands on puts it last there.
            Word::Orbit { to, .. } => Some(
                Moved {
                    to: *to,
                    word: Some(word),
                }
                .into(),
            ),
            Word::Free { on, .. } => (task.without_owner != Some(*on)).then(|| {
                MergesWithoutOwner {
                    on: *on,
                    decision: None,
                    word: Some(word),
                }
                .into()
            }),
            Word::Pause { on: true, .. } => task.paused.is_none().then(|| Paused { word }.into()),
            Word::Pause { on: false, .. } => task.paused.is_some().then(|| Resumed { word }.into()),
            _ => None,
        }
    }
}
