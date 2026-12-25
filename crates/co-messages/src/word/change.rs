//! What a word of the owner's changes: whether all work is held, the orbit of a task or of a row, the switch over its merges, its pause,
//! how this machine's builds go, when an item of the owner's list comes back, and each of them but the hold taken back:
//! another word ends that. The line it writes carries the word's number.

use std::collections::HashMap;

use co_core::company::{OWNER, OWNER_WORD};
use co_core::{
    At, Body, CompanyRoles, Event, MemberName, MergesWithoutOwner, Moved, Paused, Refusal, Refuses, Resumed, Routing,
    RowMoved, Taken, TaskId, Unplaced, WordId,
};
use co_github::NoCarry;
use co_ledger::decisions::RowName;
use co_store::roster::{Change, Hold, Proof, Quieted, Roster, RosterError, Session};
use co_store::store::{Store, StoreError, Writer};
use co_store::task::{LoadError, Task, TaskFile, Tasks as _};
use co_store::{Plan, Row};
use thiserror::Error;

use crate::awaited::{Item, NotListed};
use crate::messages::mailroom::{Mailroom, MailroomError};
use crate::messages::record::{AwaitedLater, Record};
use crate::messages::room::{Room, Unappended};

use super::{NotSaid, Said, Word, Words};

/// What the owner's words changed in the store, and the only writer of such a change.
pub struct Changes<'c> {
    /// The tasks and the staff log.
    pub store: &'c Store,
    /// The routing, for the triage questions' words.
    pub routing: &'c Routing,
    /// The mailroom, which holds the owner's list.
    pub room: &'c Room,
    /// The owner's words, which hold the one an [`Word::Undo`] names.
    pub words: &'c Words,
}

/// What a word changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Applied {
    /// Nothing in the store: the word is for a member.
    Nothing,
    /// The task, as it stands then.
    Task(Box<Task>),
    /// Where a row stands.
    Row {
        /// Its task, as it stands then.
        task: Box<Task>,
        /// The row, as the plan has it then; none where it closed since the word.
        row: Option<Box<Row>>,
    },
    /// The task, whose log says which member was put on which row.
    Put(Box<Task>),
    /// The item of the owner's list, as it stands then.
    Item(Box<Item>),
    /// Whether all work is held.
    Work {
        /// Whether the hold stands.
        held: bool,
    },
    /// How this machine's builds go: slowly, or not.
    Builds {
        /// Whether they go slowly.
        slow: bool,
    },
}

/// Why a word changed nothing.
#[derive(Debug, Error)]
pub enum NotChanged {
    /// The task is closed.
    #[error("{0} is closed")]
    Closed(TaskId),
    /// The plan has no such row open.
    #[error("{task} has no open row {row}")]
    NoRow {
        /// The task.
        task: TaskId,
        /// The row.
        row: RowName,
    },
    /// The member left the staff since the word.
    #[error("{0} is not on the staff")]
    NoMember(MemberName),
    /// The plan was edited by hand, and a write over it would pass the edit off as planned.
    #[error("the plan of {0} is being edited")]
    Edited(TaskId),
    /// The word changed nothing that could be taken back.
    #[error("{0} changed nothing: it was already like that")]
    Idle(WordId),
    /// Something else changed the same thing since.
    #[error("{by} changed it after {word}, so {word} can't be undone. Say what you want instead")]
    Since {
        /// The word, or the one to take back.
        word: WordId,
        /// Who changed it.
        by: String,
    },
    /// The word to take back is none this can take back.
    #[error(transparent)]
    Word(#[from] NotSaid),
    /// The word lifts no hold: it was said before the one that stands.
    #[error(transparent)]
    Lift(#[from] Refusal),
    /// The staff log does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// A line of the staff log was not written.
    #[error("the staff log's line: {0}")]
    Line(#[from] serde_json::Error),
    /// The task does not read, or its log took no line.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The log of the messages took no line.
    #[error("the item's time did not log: {0}")]
    Mailroom(#[from] MailroomError),
    /// The store took nothing.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl NotChanged {
    /// Whether it may pass by itself: a file that did not read, not an answer to the word.
    pub(crate) fn passes(&self) -> bool {
        match self {
            NotChanged::Closed(_)
            | NotChanged::NoRow { .. }
            | NotChanged::NoMember(_)
            | NotChanged::Idle(_)
            | NotChanged::Since { .. }
            | NotChanged::Lift(_)
            | NotChanged::Word(NotSaid::Gone(_)) => false,
            NotChanged::Edited(_)
            | NotChanged::Word(_)
            | NotChanged::Roster(_)
            | NotChanged::Line(_)
            | NotChanged::Task(_)
            | NotChanged::Mailroom(_)
            | NotChanged::Store(_) => true,
        }
    }
}

impl Refuses for NotChanged {}

/// What a word can change in a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thing<'w> {
    Orbit,
    /// The orbit of the row with this id.
    Row(&'w RowName),
    Free,
    Pause,
}

impl<'w> Thing<'w> {
    /// What `word` changes, and in which task; none for a word that changes no task's log.
    fn of(word: &'w Word) -> Option<(Thing<'w>, &'w TaskId)> {
        match word {
            Word::Orbit { task, .. } => Some((Thing::Orbit, task)),
            Word::RowOrbit { task, row, .. } => Some((Thing::Row(row), task)),
            Word::Free { task, .. } => Some((Thing::Free, task)),
            Word::Pause { task, .. } => Some((Thing::Pause, task)),
            Word::Answer { .. }
            | Word::AskBack { .. }
            | Word::Task { .. }
            | Word::Line { .. }
            | Word::About { .. }
            | Word::Staff { .. }
            | Word::Assign { .. }
            | Word::Stop
            | Word::GoOn
            | Word::Later { .. }
            | Word::Quiet { .. }
            | Word::Undo { .. } => None,
        }
    }

    /// Whether `body` changed this.
    fn changed(self, body: &Body) -> bool {
        match (self, body) {
            (Thing::Orbit, Body::Moved(_) | Body::Unplaced(_))
            | (Thing::Free, Body::MergesWithoutOwner(_))
            | (Thing::Pause, Body::Paused(_) | Body::Resumed(_)) => true,
            (Thing::Row(row), Body::RowMoved(moved)) => moved.row == row.to_string(),
            _ => false,
        }
    }

    /// The word that `body` came from; none for a change that no word can make, and for one from a command.
    fn word(body: &Body) -> Option<WordId> {
        match body {
            Body::Moved(moved) => moved.word,
            Body::Unplaced(unplaced) => Some(unplaced.word),
            Body::RowMoved(moved) => moved.word,
            Body::Taken(taken) => taken.word,
            Body::MergesWithoutOwner(set) => set.word,
            Body::Paused(paused) => Some(paused.word),
            Body::Resumed(resumed) => Some(resumed.word),
            _ => None,
        }
    }

    /// The change by which `task` stands again as before the change of `taken`, under the number `word`.
    fn back(self, task: &Task, taken: WordId, word: WordId) -> Result<Body, NotChanged> {
        let mut changes = task.changes(self);
        let last = changes.next();
        match last {
            Some((_, Some(by))) if by == taken => {}
            Some((event, by)) if task.changed_by(taken) => {
                return Err(task.since(taken, event, by));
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
            Thing::Row(row) => RowMoved {
                row: row.to_string(),
                to: match before {
                    Some(Body::RowMoved(moved)) => moved.to,
                    _ => None,
                },
                word: Some(word),
            }
            .into(),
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

    /// The changes of `thing`, the last first, each with the word it came from.
    fn changes(&self, thing: Thing<'_>) -> impl Iterator<Item = (&Event, Option<WordId>)>;

    /// Refuses `said` once a later word or a member has changed `thing` after it: the form of a word that changed
    /// nothing can come again, and what was said since stands.
    fn not_overtaken(&self, said: &Said, thing: Thing<'_>) -> Result<(), NotChanged>;

    /// The refusal of `word`, after which `event`, of the word `by`, changed the same thing.
    fn since(&self, word: WordId, event: &Event, by: Option<WordId>) -> NotChanged;
}

impl Changed for Task {
    fn changed_by(&self, word: WordId) -> bool {
        let mut words = self.events.iter().filter_map(|event| Thing::word(&event.body));
        words.any(|by| by == word)
    }

    fn changes(&self, thing: Thing<'_>) -> impl Iterator<Item = (&Event, Option<WordId>)> {
        let changed = self.events.iter().rev().filter(move |event| thing.changed(&event.body));
        changed.map(|event| (event, Thing::word(&event.body)))
    }

    fn since(&self, word: WordId, event: &Event, by: Option<WordId>) -> NotChanged {
        let by = match by {
            Some(by) => format!("{OWNER} ({by})"),
            None => {
                let name = self.names.get(&event.session).filter(|name| !name.is_empty());
                name.unwrap_or(&event.session).clone()
            }
        };
        NotChanged::Since { word, by }
    }

    fn not_overtaken(&self, said: &Said, thing: Thing<'_>) -> Result<(), NotChanged> {
        match self.changes(thing).next() {
            Some((event, by)) if by.map_or(event.at > said.at, |by| by > said.id) => {
                Err(self.since(said.id, event, by))
            }
            _ => Ok(()),
        }
    }
}

impl Changes<'_> {
    /// Changes what `said` says, and answers what it is about as it stands then. The same word again changes nothing
    /// more, and a word that says what stands already writes no line for a task. It is refused for a closed task, and
    /// once something else has changed the same thing after the word, or after the one to take back.
    pub fn apply(&self, said: &Said) -> Result<Applied, NotChanged> {
        let Some(word) = &said.word else {
            return Ok(Applied::Nothing);
        };
        let undone = match word {
            Word::Undo { word } => Some(self.words.get(*word)?),
            _ => None,
        };
        let names = undone.as_ref().map_or(Some(word), |undone| undone.word.as_ref());
        match word {
            Word::Stop => return self.stop(said).map(|held| Applied::Work { held }),
            Word::GoOn => return self.go_on(said).map(|held| Applied::Work { held }),
            Word::Assign {
                member,
                task,
                row: Some(row),
            } => {
                let task = self.put(said, member, task, row)?;
                return Ok(Applied::Put(Box::new(task)));
            }
            _ => {}
        }
        if let Some(Word::Later { item, until }) = names {
            let item = match &undone {
                Some(undone) => self.put_off(said, *item, |before| Changes::back(before, undone.id)),
                None => self.put_off(said, *item, |_| Ok(Some(*until))),
            };
            return Ok(Applied::Item(Box::new(item?)));
        }
        if let Some(Word::Quiet { on }) = names {
            let taken = undone.as_ref().map(|undone| undone.id);
            return self.builds(said, *on, taken).map(|slow| Applied::Builds { slow });
        }
        let Some((thing, id)) = names.and_then(Thing::of) else {
            return Ok(Applied::Nothing);
        };
        let (task, row) = self.store.write(|write| {
            let task = write.load(&id.to_string())?;
            let row = match thing {
                Thing::Row(row) => {
                    let plan = Plan::from(write.text(&task.id, TaskFile::Plan)?.as_str());
                    plan.unfinished_row(&row.to_string()).map(Box::new)
                }
                _ => None,
            };
            if task.changed_by(said.id) {
                return Ok((task, row));
            }
            if !task.open() {
                return Err(NotChanged::Closed(id.clone()));
            }
            if let (Thing::Row(name), None) = (thing, &row) {
                return Err(NotChanged::NoRow {
                    task: id.clone(),
                    row: name.clone(),
                });
            }
            let body = match &undone {
                Some(undone) => Some(thing.back(&task, undone.id, said.id)?),
                None => {
                    task.not_overtaken(said, thing)?;
                    word.body(&task, said.id)
                }
            };
            let Some(body) = body else { return Ok((task, row)) };
            let writer = Writer {
                session: &Session {
                    id: OWNER_WORD.to_owned(),
                    claude: None,
                },
                routing: self.routing,
                carry: &mut NoCarry,
            };
            Ok::<_, NotChanged>((write.append(&task.id, body, writer, None)?, row))
        })?;
        let task = Box::new(task);
        Ok(match thing {
            Thing::Row(_) => Applied::Row { task, row },
            Thing::Orbit | Thing::Free | Thing::Pause => Applied::Task(task),
        })
    }

    /// Writes `name` into the plan of the task `id` as the owner of its row `row`, whoever the row was for or had it, and
    /// the take under the number of `said`. The task as it stands then.
    fn put(&self, said: &Said, name: &MemberName, id: &TaskId, row: &RowName) -> Result<Task, NotChanged> {
        self.store.write(|write| {
            let task = write.load(&id.to_string())?;
            if task.changed_by(said.id) {
                return Ok(task);
            }
            if !task.open() {
                return Err(NotChanged::Closed(id.clone()));
            }
            let row_id = row.to_string();
            let later = task.events.iter().rev().find(|event| match &event.body {
                Body::Taken(taken) => taken.row == row_id,
                Body::Left(left) => left.row == row_id,
                _ => false,
            });
            if let Some(event) = later {
                let by = Thing::word(&event.body);
                if by.map_or(event.at > said.at, |by| by > said.id) {
                    return Err(task.since(said.id, event, by));
                }
            }
            let roster = Roster::of(write)?;
            let member = roster
                .member(name.as_str())
                .ok_or_else(|| NotChanged::NoMember(name.clone()))?;
            let session = Session {
                id: member.session.clone(),
                claude: None,
            };
            let member_id = task.member_of(&session).unwrap_or(&session.id).to_owned();
            let shown = task.names.get(&member_id).unwrap_or(&member.name).clone();
            let planned = self.store.snapshot()?.planned(task.id.as_str())?;
            let mut found = None;
            write.replace(
                task.id.as_str(),
                TaskFile::Plan,
                |text| {
                    if text != planned {
                        return Err(NotChanged::Edited(id.clone()));
                    }
                    let plan = Plan::from(text);
                    let open = plan.unfinished_row(&row_id).ok_or_else(|| NotChanged::NoRow {
                        task: id.clone(),
                        row: row.clone(),
                    })?;
                    let owners = HashMap::from([(open.line.clone(), open.given_to(&shown))]);
                    found = Some(open.repos_in(&task.repos));
                    Ok(plan.with_owners(&owners))
                },
                TaskFile::Plan.name(),
            )?;
            let taken = Taken {
                // A role it holds in the task already stays its own.
                role: match task.members.get(&member_id) {
                    Some(held) => held.clone(),
                    None => CompanyRoles::position_of(&member.role).to_owned(),
                },
                member: member_id,
                name: shown,
                row: row_id,
                repos: found.unwrap_or_default(),
                word: Some(said.id),
            };
            let writer = Writer {
                session: &Session {
                    id: OWNER_WORD.to_owned(),
                    claude: None,
                },
                routing: self.routing,
                carry: &mut NoCarry,
            };
            Ok(write.append(&task.id, taken.into(), writer, None)?)
        })
    }

    /// Writes the owner's hold of all work under the number of `said`, also while one stands, so that nothing the owner
    /// said before lifts it; whether one stands then. The same word again writes nothing: only
    /// another word holds again.
    fn stop(&self, said: &Said) -> Result<bool, NotChanged> {
        self.store.write(|write| {
            let roster = Roster::of(write)?;
            let entry = said.id.to_string();
            if roster.held_by(&entry) {
                return Ok(roster.hold.is_some());
            }
            let hold = Hold {
                at: At::exact(write.now()),
                entry,
                words: said.sentence.clone(),
            };
            write.add_rows(&[Change::from(hold)], "held")?;
            Ok(true)
        })
    }

    /// Lifts the owner's hold of all work under the number of `said`; whether one stands then. Where none stands, and for
    /// the same word again, it writes nothing. It is refused for a word said before the hold.
    fn go_on(&self, said: &Said) -> Result<bool, NotChanged> {
        self.store.write(|write| {
            let roster = Roster::of(write)?;
            if roster.hold.is_none() || roster.lifts.contains(&said.id.to_string()) {
                return Ok(roster.hold.is_some());
            }
            let proof = Proof::Word {
                id: said.id,
                at: said.at,
                typed: &said.sentence,
            };
            let lift = roster.lift(&proof, write.now())?;
            write.add_rows(&[lift], "lifted")?;
            Ok(false)
        })
    }

    /// Writes under the number of `said` when item `n` of the owner's list comes back: at what `until` answers for the
    /// times it was put off before. Whoever added it is told, with its next wake. The item as it stands then.
    fn put_off(
        &self,
        said: &Said,
        n: u32,
        until: impl FnOnce(&[AwaitedLater]) -> Result<Option<At>, NotChanged>,
    ) -> Result<Item, NotChanged> {
        let staged = |mailroom: &Mailroom| {
            let item = mailroom.awaited_item(n).ok_or(NotSaid::Gone(NotListed(n)))?;
            let before = mailroom.put_off(n);
            if before.iter().any(|later| later.word == said.id) {
                return Ok((Vec::new(), ()));
            }
            if let Some(last) = before.last().filter(|last| last.word > said.id) {
                return Err(Changes::since(said.id, last));
            }
            let later = AwaitedLater {
                n,
                at: said.at,
                // One taken back to a time that is over waits on the owner at once.
                until: until(before)?.filter(|until| *until > said.at),
                word: said.id,
            };
            let notice = item.moved(&later);
            Ok((
                vec![
                    Record::AwaitedLater(later),
                    Record::Sent(notice.sent(mailroom.next_id())),
                ],
                (),
            ))
        };
        let stands = |mailroom: &Mailroom, ()| mailroom.awaited_item(n).map(|item| mailroom.item(item));
        let item = self.room.append(staged, stands).map_err(|e| match e {
            Unappended::Refused(refused) => refused,
            Unappended::Unlogged(error) => NotChanged::Mailroom(error),
        })?;
        item.ok_or(NotSaid::Gone(NotListed(n)).into())
    }

    /// When an item came back before the word `taken` put it off, which has to be the last of `before`.
    fn back(before: &[AwaitedLater], taken: WordId) -> Result<Option<At>, NotChanged> {
        match before {
            [earlier @ .., last] if last.word == taken => Ok(earlier.last().and_then(|later| later.until)),
            [.., last] if before.iter().any(|later| later.word == taken) => Err(Changes::since(taken, last)),
            _ => Err(NotChanged::Idle(taken)),
        }
    }

    /// The refusal of `word`, after which `last` put the same item off.
    fn since(word: WordId, last: &AwaitedLater) -> NotChanged {
        NotChanged::Since {
            word,
            by: format!("{OWNER} ({})", last.word),
        }
    }

    /// Writes under the number of `said` that the builds go slowly, where `on` says so, or as they went before the word
    /// `taken`; whether they do then.
    fn builds(&self, said: &Said, on: bool, taken: Option<WordId>) -> Result<bool, NotChanged> {
        self.store.write(|write| {
            let quiet = Roster::of(write)?.quiet;
            let slow = |quieted: Option<&Quieted>| quieted.is_some_and(|quieted| quieted.on);
            let (last, before) = (quiet.last(), quiet.iter().rev().nth(1));
            let by = |word| move |quieted: &Quieted| quieted.word == Some(word);
            if quiet.iter().any(by(said.id)) {
                return Ok(slow(last));
            }
            let since = |word, last: &Quieted| NotChanged::Since {
                word,
                by: match last.word {
                    Some(word) => format!("{} ({word})", last.by),
                    None => last.by.clone(),
                },
            };
            // A press for what the log says already is written too: somebody may have set the file by hand since.
            let on = match (taken, last) {
                (None, Some(last)) if last.word.map_or(last.at > said.at, |by| by > said.id) => {
                    return Err(since(said.id, last));
                }
                (None, _) => on,
                (Some(taken), Some(last)) if by(taken)(last) => slow(before),
                (Some(taken), Some(last)) if quiet.iter().any(by(taken)) => return Err(since(taken, last)),
                (Some(taken), _) => return Err(NotChanged::Idle(taken)),
            };
            let quieted = Quieted {
                at: write.now().into(),
                on,
                by: OWNER.to_owned(),
                word: Some(said.id),
            };
            write.add_rows(&[Change::Quiet(quieted)], "quiet")?;
            Ok(on)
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
            Word::RowOrbit { row, to, .. } => Some(
                RowMoved {
                    row: row.to_string(),
                    to: Some(*to),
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
