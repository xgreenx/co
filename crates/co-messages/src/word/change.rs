//! What a word of the owner's changes: whether all work is held, the orbit of a task or of a row, the place of either in
//! the orders, whether a row is cancelled, the switch over a task's merges, its pause, how this machine's builds go, when an item of the owner's list comes back, and each of them but the hold taken back:
//! another word ends that. The line it writes carries the word's number.

use std::{
    collections::HashMap,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    CompanyRoles,
    Event,
    MemberName,
    MergesWithoutOwner,
    Moved,
    Paused,
    Refusal,
    Refuses,
    Repo,
    Resumed,
    RowCancelled,
    RowMoved,
    TakeSaid,
    Taken,
    TaskId,
    Unplaced,
    WordId,
    company::{
        OWNER,
        OWNER_WORD,
    },
};
use co_github::NoCarry;
use co_ledger::decisions::RowName;
use co_store::{
    DROPPED,
    LastPlanned,
    Plan,
    Row,
    order::{
        Base,
        OrderError,
        Orders,
        Put,
        PutError,
        Stamp,
        Subtask,
        Work,
    },
    roster::{
        Change,
        Hold,
        Proof,
        Quieted,
        Roster,
        RosterError,
        Session,
    },
    settings::SettingsSet,
    store::{
        Store,
        StoreError,
        Write,
        Writer,
    },
    task::{
        LoadError,
        Of,
        Task,
        TaskFile,
        Tasks as _,
    },
};
use thiserror::Error;

use crate::{
    awaited::{
        Item,
        NotListed,
    },
    messages::{
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            AwaitedLater,
            Record,
        },
        room::{
            Room,
            Unappended,
        },
    },
};

use super::{
    Altered,
    NotSaid,
    Said,
    Word,
    Words,
};

/// What the owner's words changed in the store, and the only writer of such a change.
pub struct Changes<'c> {
    /// The tasks and the staff log.
    pub store: &'c Store,
    /// The settings of this turn, whose routing has the triage questions' words.
    pub settings: Arc<SettingsSet>,
    /// The mailroom, which holds the owner's list.
    pub room: &'c Room,
    /// The owner's words, which hold the one an [`Word::Undo`] names.
    pub words: &'c Words,
}

/// What a word changed.
#[derive(Clone, Debug)]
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
        /// The open rows that wait for one that the word cancelled.
        waiting: Vec<Subtask>,
    },
    /// The task, whose log says which member was put on which row.
    Put(Box<Task>),
    /// An order of the work.
    Order,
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
    /// The row has requests that are open.
    #[error(
        "{row} has an open request: {requests}. Once it is merged or closed, say it again"
    )]
    Requested {
        /// The row's id.
        row: String,
        /// Their links.
        requests: String,
    },
    /// The plan takes no state for the row.
    #[error("{0}")]
    Plan(Refusal),
    /// The word changed nothing that could be taken back.
    #[error("{0} changed nothing: it was already like that")]
    Idle(WordId),
    /// Something else changed the same thing since.
    #[error(
        "{by} changed it after {word}, so {word} can't be undone. Say what you want instead"
    )]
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
    /// The order changed after the owner read it.
    #[error("the order changed since you read it; the list shows it as it is now")]
    Reordered,
    /// Nothing was put at the place.
    #[error(transparent)]
    Put(PutError),
    /// The orders of the work do not read.
    #[error(transparent)]
    Order(#[from] OrderError),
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
            | NotChanged::Requested { .. }
            | NotChanged::Plan(_)
            | NotChanged::Idle(_)
            | NotChanged::Since { .. }
            | NotChanged::Lift(_)
            | NotChanged::Reordered
            | NotChanged::Put(
                PutError::Closed(_) | PutError::NoRow(_) | PutError::NotSet(_),
            )
            | NotChanged::Word(NotSaid::Gone(_)) => false,
            NotChanged::Edited(_)
            | NotChanged::Word(_)
            | NotChanged::Roster(_)
            | NotChanged::Put(
                PutError::Order(_) | PutError::Task(_) | PutError::Store(_),
            )
            | NotChanged::Order(_)
            | NotChanged::Task(_)
            | NotChanged::Mailroom(_)
            | NotChanged::Store(_) => true,
        }
    }
}

impl Refuses for NotChanged {}

impl From<PutError> for NotChanged {
    fn from(error: PutError) -> NotChanged {
        match error {
            PutError::Order(OrderError::Moved { .. }) => NotChanged::Reordered,
            other => NotChanged::Put(other),
        }
    }
}

/// What a word can change in a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thing<'w> {
    Orbit,
    /// The orbit of the row with this id.
    Row(&'w RowName),
    /// Whether the row with this id is cancelled.
    Cancel(&'w RowName),
    Free,
    Pause,
}

impl<'w> Thing<'w> {
    /// What `word` changes, and in which task; none for a word that changes no task's log.
    fn of(word: &'w Word) -> Option<(Thing<'w>, &'w TaskId)> {
        let parts = word.parts();
        match parts.alters {
            Some(Altered::Task(thing)) => Some((thing, parts.task?)),
            Some(Altered::Item | Altered::Builds) | None => None,
        }
    }

    /// Whether `body` changed this.
    fn changed(self, body: &Body) -> bool {
        match (self, body) {
            (Thing::Orbit, Body::Moved(_) | Body::Unplaced(_))
            | (Thing::Free, Body::MergesWithoutOwner(_))
            | (Thing::Pause, Body::Paused(_) | Body::Resumed(_)) => true,
            (Thing::Row(row), Body::RowMoved(moved)) => moved.row == row.to_string(),
            (Thing::Cancel(row), Body::RowCancelled(cancelled)) => {
                cancelled.row == row.to_string()
            }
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
            Body::RowCancelled(cancelled) => Some(cancelled.word),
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
            Thing::Cancel(row) => RowCancelled {
                row: row.to_string(),
                state: None,
                word,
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
    fn changes(&self, thing: Thing<'_>)
    -> impl Iterator<Item = (&Event, Option<WordId>)>;

    /// Refuses `said` once a later word or a member has changed `thing` after it: the form of a word that changed
    /// nothing can come again, and what was said since stands.
    fn not_overtaken(&self, said: &Said, thing: Thing<'_>) -> Result<(), NotChanged>;

    /// The refusal of `word`, after which `event`, of the word `by`, changed the same thing.
    fn since(&self, word: WordId, event: &Event, by: Option<WordId>) -> NotChanged;
}

impl Changed for Task {
    fn changed_by(&self, word: WordId) -> bool {
        let mut words = self
            .events
            .iter()
            .filter_map(|event| Thing::word(&event.body));
        words.any(|by| by == word)
    }

    fn changes(
        &self,
        thing: Thing<'_>,
    ) -> impl Iterator<Item = (&Event, Option<WordId>)> {
        let changed = self
            .events
            .iter()
            .rev()
            .filter(move |event| thing.changed(&event.body));
        changed.map(|event| (event, Thing::word(&event.body)))
    }

    fn since(&self, word: WordId, event: &Event, by: Option<WordId>) -> NotChanged {
        let by = match by {
            Some(by) => format!("{OWNER} ({by})"),
            None => {
                let name = self
                    .names
                    .get(&event.session)
                    .filter(|name| !name.is_empty());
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
        if let Some((put, base)) = word.put() {
            return self.put(said, put, base).map(|()| Applied::Order);
        }
        let undone = match word {
            Word::Undo { word } => Some(self.words.get(*word)?),
            _ => None,
        };
        let names = undone
            .as_ref()
            .map_or(Some(word), |undone| undone.word.as_ref());
        match word {
            Word::Stop => return self.stop(said).map(|held| Applied::Work { held }),
            Word::GoOn => return self.go_on(said).map(|held| Applied::Work { held }),
            Word::Assign {
                member,
                task,
                row: Some(row),
            } => {
                let task = self.assign(said, member, task, row)?;
                return Ok(Applied::Put(Box::new(task)));
            }
            _ => {}
        }
        if let Some(Word::Later { item, until }) = names {
            let item = match &undone {
                Some(undone) => {
                    self.put_off(said, *item, |before| Changes::back(before, undone.id))
                }
                None => self.put_off(said, *item, |_| Ok(Some(*until))),
            };
            return Ok(Applied::Item(Box::new(item?)));
        }
        if let Some(Word::Quiet { on }) = names {
            let taken = undone.as_ref().map(|undone| undone.id);
            return self
                .builds(said, *on, taken)
                .map(|slow| Applied::Builds { slow });
        }
        let Some((thing, id)) = names.and_then(Thing::of) else {
            return Ok(Applied::Nothing);
        };
        let (task, row) = self.store.write(|write| {
            let task = write.load(&id.to_string())?;
            let row = match thing {
                Thing::Row(row) => {
                    let plan = write.plan(&task.id)?;
                    plan.unfinished_row(&row.to_string()).map(Box::new)
                }
                // The one a word cancels is still to be done, the one an undo gives back is not.
                Thing::Cancel(row) => {
                    let plan = write.plan(&task.id)?;
                    plan.one_row(&row.to_string()).ok().map(Box::new)
                }
                _ => None,
            };
            if task.changed_by(said.id) {
                return Ok((task, row));
            }
            if !task.open() {
                return Err(NotChanged::Closed(id.clone()));
            }
            let closed = |row: &Option<Box<Row>>| {
                row.as_ref()
                    .is_none_or(|row| undone.is_none() && !row.unfinished())
            };
            if let Thing::Row(name) | Thing::Cancel(name) = thing
                && closed(&row)
            {
                return Err(NotChanged::NoRow {
                    task: id.clone(),
                    row: name.clone(),
                });
            }
            let body = match &undone {
                Some(undone) => Some(thing.back(&task, undone.id, said.id)?),
                None => {
                    task.not_overtaken(said, thing)?;
                    word.body(&task, row.as_deref(), said.id)
                }
            };
            let Some(body) = body else {
                return Ok((task, row))
            };
            if let (Body::RowCancelled(cancelled), Some(row)) = (&body, &row) {
                self.cancel(write, &task, row, cancelled)?;
            }
            let writer = Writer {
                session: &Session {
                    id: OWNER_WORD.to_owned(),
                    claude: None,
                },
                routing: &self.settings.config.routing,
                carry: &mut NoCarry,
            };
            let written = Stamp {
                at: write.now().into(),
                by: OWNER_WORD.to_owned(),
                base: Base::default(),
                word: Some(said.id),
            };
            let orders = Orders::of(write)?;
            if let Some(moved) = orders.moved(write, &task, &body, written)? {
                write.add_rows(&[moved], "order")?;
            }
            Ok::<_, NotChanged>((write.append(&task.id, body, writer, None)?, row))
        })?;
        let task = Box::new(task);
        Ok(match thing {
            Thing::Cancel(name) if undone.is_none() => Applied::Row {
                task,
                row,
                waiting: self.waiting(id, name)?,
            },
            Thing::Row(_) | Thing::Cancel(_) => Applied::Row {
                task,
                row,
                waiting: Vec::new(),
            },
            Thing::Orbit | Thing::Free | Thing::Pause => Applied::Task(task),
        })
    }

    /// Writes `name` into the plan of the task `id` as the owner of its row `row`, whoever the row was for or had it, and
    /// the take under the number of `said`. The task as it stands then.
    fn assign(
        &self,
        said: &Said,
        name: &MemberName,
        id: &TaskId,
        row: &RowName,
    ) -> Result<Task, NotChanged> {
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
            let last = LastPlanned::of(self.store.reading(), &task.id)?;
            let mut found = None;
            write.replace(
                task.id.as_str(),
                TaskFile::Plan,
                |text| {
                    if last.refusal(text).is_some() {
                        return Err(NotChanged::Edited(id.clone()));
                    }
                    let plan = Plan::from(text);
                    let open = plan.unfinished_row(&row_id).ok_or_else(|| {
                        NotChanged::NoRow {
                            task: id.clone(),
                            row: row.clone(),
                        }
                    })?;
                    let owners =
                        HashMap::from([(open.line.clone(), open.given_to(&shown))]);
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
                repos: found.iter().flatten().map(Repo::to_string).collect(),
                word: Some(said.id),
                said: TakeSaid::default(),
            };
            let writer = Writer {
                session: &Session {
                    id: OWNER_WORD.to_owned(),
                    claude: None,
                },
                routing: &self.settings.config.routing,
                carry: &mut NoCarry,
            };
            Ok(write.append(&task.id, taken.into(), writer, None)?)
        })
    }

    /// The open rows of all tasks that wait for `row` of `task`.
    fn waiting(&self, task: &TaskId, row: &RowName) -> Result<Vec<Subtask>, NotChanged> {
        let Work(open) = Work::of(&**self.store.reading())?;
        let (task, row) = (task.to_string(), row.to_string());
        let mut waiting = Vec::new();
        for (of, rows) in &open {
            let Ok(id) = of.id.parse::<TaskId>() else {
                continue
            };
            let names = |one: &&Row| {
                one.needs
                    .iter()
                    .any(|need| need.row(&of.id) == Some((&task, &row)))
            };
            waiting.extend(
                rows.iter()
                    .filter(|one| one.unfinished())
                    .filter(names)
                    .map(|one| Subtask {
                        task: id.clone(),
                        row: one.id().to_owned(),
                    }),
            );
        }
        Ok(waiting)
    }

    /// Drops `row` in the plan of `task`, or gives it the state again that it had before the cancel that `cancelled` takes
    /// back. Refused while a request of the row is open, and where the plan was changed since.
    fn cancel(
        &self,
        write: &mut Write<'_>,
        task: &Task,
        row: &Row,
        cancelled: &RowCancelled,
    ) -> Result<(), NotChanged> {
        let name = &cancelled.row;
        let Some(stands) = &row.state else {
            let id = &task.id;
            return Err(NotChanged::Plan(Refusal::new(format!(
                "the plan of {id} has no column for the state of {name}"
            ))));
        };
        let state = match cancelled.state {
            Some(_) => {
                let open: Vec<String> = task
                    .open_requests_of(row.id(), Of::Work)
                    .map(ToString::to_string)
                    .collect();
                if !open.is_empty() {
                    return Err(NotChanged::Requested {
                        row: name.clone(),
                        requests: open.join(", "),
                    });
                }
                DROPPED
            }
            None => {
                let before =
                    task.events
                        .iter()
                        .rev()
                        .find_map(|event| match &event.body {
                            Body::RowCancelled(before) if before.row == *name => {
                                before.state.as_deref()
                            }
                            _ => None,
                        });
                if stands != DROPPED {
                    return Err(NotChanged::Plan(Refusal::new(format!(
                        "the plan says `{stands}` of {name} by now, so its cancel is not taken back"
                    ))));
                }
                before.unwrap_or_default()
            }
        };
        let last = LastPlanned::of(self.store.reading(), &task.id)?;
        let over = |held: &str| match last.refusal(held) {
            Some(refusal) => Err(NotChanged::Plan(refusal)),
            None => Ok(Plan::from(held).with_state(row, state)),
        };
        write.replace(&task.id, TaskFile::Plan, over, TaskFile::Plan.name())?;
        Ok(())
    }

    /// Writes the order that `put` makes of `base` under the number of `said`; the same word again writes nothing.
    fn put(&self, said: &Said, put: Put, base: Base) -> Result<(), NotChanged> {
        self.store.write(|write| {
            let orders = Orders::of(write)?;
            if orders.changed_by(said.id) {
                return Ok(());
            }
            let written = Stamp {
                at: write.now().into(),
                by: OWNER_WORD.to_owned(),
                base,
                word: Some(said.id),
            };
            let change = put.clone().change(write, &orders, written)?;
            Ok(write.add_rows(&[change], "order")?)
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
                except: Default::default(),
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
                prompts: &[],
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
            let item = mailroom
                .awaited_item(n)
                .ok_or(NotSaid::Gone(NotListed(n)))?;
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
        let stands = |mailroom: &Mailroom, ()| {
            mailroom.awaited_item(n).map(|item| mailroom.item(item))
        };
        let item = self.room.append(staged, stands).map_err(|e| match e {
            Unappended::Refused(refused) => refused,
            Unappended::Unlogged(error) => NotChanged::Mailroom(error),
        })?;
        item.ok_or(NotSaid::Gone(NotListed(n)).into())
    }

    /// When an item came back before the word `taken` put it off, which has to be the last of `before`.
    fn back(before: &[AwaitedLater], taken: WordId) -> Result<Option<At>, NotChanged> {
        match before {
            [earlier @ .., last] if last.word == taken => {
                Ok(earlier.last().and_then(|later| later.until))
            }
            [.., last] if before.iter().any(|later| later.word == taken) => {
                Err(Changes::since(taken, last))
            }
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
    fn builds(
        &self,
        said: &Said,
        on: bool,
        taken: Option<WordId>,
    ) -> Result<bool, NotChanged> {
        self.store.write(|write| {
            let quiet = Roster::of(write)?.quiet;
            let slow =
                |quieted: Option<&Quieted>| quieted.is_some_and(|quieted| quieted.on);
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
                (None, Some(last))
                    if last.word.map_or(last.at > said.at, |by| by > said.id) =>
                {
                    return Err(since(said.id, last));
                }
                (None, _) => on,
                (Some(taken), Some(last)) if by(taken)(last) => slow(before),
                (Some(taken), Some(last)) if quiet.iter().any(by(taken)) => {
                    return Err(since(taken, last))
                }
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
    /// What it puts where, and the order that the owner read; none for a word that puts nothing at a place.
    fn put(&self) -> Option<(Put, Base)> {
        let subtask = |task: &TaskId, row: &RowName| Subtask {
            task: task.clone(),
            row: row.to_string(),
        };
        Some(match self {
            Word::PlaceTask { task, at, base } => {
                let (task, at) = (task.clone(), at.get() - 1);
                (Put::Task { task, at }, *base)
            }
            Word::PlaceRow {
                task,
                row,
                at,
                base,
            } => {
                let (row, at) = (subtask(task, row), at.get() - 1);
                (Put::Row { row, at }, *base)
            }
            Word::SetRow {
                task,
                row,
                at,
                base,
            } => {
                let (row, at) = (subtask(task, row), at.get() - 1);
                (Put::Set { row, at }, *base)
            }
            Word::UnsetRow { task, row, base } => {
                let row = subtask(task, row);
                (Put::Unset { row }, *base)
            }
            _ => return None,
        })
    }

    /// The line it writes in the log of `task` about it or its `row`, under its number `word`; none where it stands so
    /// already.
    fn body(&self, task: &Task, row: Option<&Row>, word: WordId) -> Option<Body> {
        match self {
            Word::Cancel { row: name, .. } => row.map(|row| {
                RowCancelled {
                    row: name.to_string(),
                    state: Some(row.state.clone().unwrap_or_default()),
                    word,
                }
                .into()
            }),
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
            Word::Pause { on: true, .. } => {
                task.paused.is_none().then(|| Paused { word }.into())
            }
            Word::Pause { on: false, .. } => {
                task.paused.is_some().then(|| Resumed { word }.into())
            }
            _ => None,
        }
    }
}
