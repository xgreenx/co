//! `page.stream`: what the page shows, whole at first, then what changed since its caller's last answer.
//!
//! The state is a set of entries, each with the number of the change that last moved it. A caller names the number it
//! holds and gets every entry with a later one, in its newest form, however many changes it missed.

use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use co_core::daemon::{Route, Serves};
use co_core::{At, Refusal, TaskId, Whole as _};
use co_messages::envelope::Seq;
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::room::{Part, Room};
use co_store::order::Subtask;
use serde::{Deserialize, Serialize};

use crate::follow::Waiting;
use crate::table::{EpicFacts, RowFacts, Table, TableRoute, TableRow};
use crate::tasks::Bases;

/// How many entries that went are remembered. Whoever was away for more gets the whole.
const GONE: usize = 1000;

/// `page.stream`: the entries that changed since the caller's last answer.
pub struct StreamRoute;

impl StreamRoute {
    /// The longest one ask waits, so a caller that went away holds the daemon's thread no longer.
    pub const POLL: Duration = Duration::from_secs(60);
    /// How many asks wait at once; one more is refused.
    pub const WAITS: usize = 8;
    /// The state is worked out no sooner than this after the last time, so changes in a row reach the pages as one.
    pub const PACE: Duration = Duration::from_millis(150);
}

impl Route for StreamRoute {
    const NAME: &'static str = "page.stream";
    type Ask = Stream;
    type Answer = Changes;
    const WRITES: bool = false;
}

/// One `page.stream` poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stream {
    /// What the caller holds; none before its first answer.
    pub known: Option<Held>,
    /// How long it may wait, at most [`StreamRoute::POLL`].
    pub poll: Duration,
}

/// Which state a caller holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// When the daemon started: the numbers of another daemon say nothing of this one's.
    pub started: At,
    /// The number of the last change in it.
    pub change: u64,
}

/// What a caller has to change in what it holds. Nothing, where the poll ended without a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    /// What the caller holds after them.
    pub held: Held,
    /// Whether they are the whole state, so that whatever else the caller holds goes.
    pub whole: bool,
    /// The entries that are new or other than before.
    pub set: Vec<Entry>,
    /// The entries that are no more.
    pub gone: Vec<Key>,
}

/// One thing that the page shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    /// What the table says of all its tasks.
    Table(Head),
    /// The rows of all open tasks in the order in which work is offered. One the page never shows is none, so each
    /// stands at its place.
    Order(Vec<Option<Subtask>>),
    /// An open task.
    Epic(StreamEpic),
    /// An unfinished row.
    Row(Box<RowFacts>),
}

/// What names an [`Entry`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// [`Entry::Table`].
    Table,
    /// [`Entry::Order`].
    Order,
    /// The [`Entry::Epic`] of this task.
    Epic(TaskId),
    /// The [`Entry::Row`] that the orders name so.
    Row(Subtask),
}

/// What the table says of all its tasks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// The open tasks in the order of the board. One the page never shows is none, so each stands at its place.
    pub epics: Vec<Option<TaskId>>,
    /// How many more rows there are that the page never shows.
    pub hidden: usize,
    /// Which orders the places are of.
    pub bases: Bases,
    /// The tasks that are missing, as their logs cannot be read.
    pub unread_in: Vec<TaskId>,
}

/// An open task and the order of its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamEpic {
    /// What it is.
    #[serde(flatten)]
    pub facts: EpicFacts,
    /// Its unfinished rows in their order. One the page never shows is none, so each stands at its place.
    pub rows: Vec<Option<Subtask>>,
}

impl Entry {
    /// What names it.
    pub fn key(&self) -> Key {
        match self {
            Entry::Table(_) => Key::Table,
            Entry::Order(_) => Key::Order,
            Entry::Epic(epic) => Key::Epic(epic.facts.id.clone()),
            Entry::Row(row) => Key::Row(row.key.clone()),
        }
    }

    /// Those of `table`.
    fn of_table(table: Table) -> Vec<Entry> {
        let head = Head {
            epics: Entry::placed(table.epics.iter().map(|epic| (epic.place, &epic.facts.id))),
            hidden: table.hidden,
            bases: table.bases,
            unread_in: table.unread_in,
        };
        let rows = || table.epics.iter().flat_map(|epic| &epic.rows);
        let order = Entry::placed(rows().map(|row| (row.global, &row.facts.key)));
        let mut entries = vec![Entry::Table(head), Entry::Order(order)];
        for epic in table.epics {
            let rows = Entry::placed(epic.rows.iter().map(|row| (row.place, &row.facts.key)));
            entries.push(Entry::Epic(StreamEpic {
                facts: epic.facts,
                rows,
            }));
            entries.extend(
                epic.rows
                    .into_iter()
                    .map(|TableRow { facts, .. }| Entry::Row(Box::new(facts))),
            );
        }
        entries
    }

    /// Each key at its place, counted from 1; one without a place stands behind the last.
    fn placed<'k, K: Clone + 'k>(keys: impl Iterator<Item = (Option<usize>, &'k K)>) -> Vec<Option<K>> {
        let mut placed = Vec::new();
        let mut last = Vec::new();
        for (place, key) in keys {
            match place.and_then(|place| place.checked_sub(1)) {
                Some(at) => {
                    if placed.len() <= at {
                        placed.resize(at + 1, None);
                    }
                    placed[at] = Some(key.clone());
                }
                None => last.push(Some(key.clone())),
            }
        }
        placed.extend(last);
        placed
    }
}

/// The `page.stream` route's handler, over the handler of the table.
pub struct Streams<T> {
    table: Arc<T>,
    room: Arc<Room>,
    started: At,
    state: Mutex<State>,
    waiting: AtomicUsize,
}

/// How often each part moved that the table is worked out from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Moved {
    mail: Seq,
    parts: [u64; 5],
}

/// What the page shows, worked out while somebody asks for it.
#[derive(Default)]
struct State {
    /// Each entry with the number of the change that last moved it.
    entries: BTreeMap<Key, (u64, Entry)>,
    /// The entries that went, with the number of that change, the earliest first.
    gone: VecDeque<(u64, Key)>,
    /// The number of the last change; the first state is the first change.
    change: u64,
    /// The last change of which an entry that went is forgotten: whoever holds an earlier state gets the whole.
    forgotten: u64,
    /// The moves before it was last worked out, so a change meanwhile is not taken for read, and when that ended.
    read: Option<(Moved, Instant)>,
}

impl State {
    /// Takes `now` for the whole state.
    fn take(&mut self, now: Vec<Entry>) {
        let next = self.change + 1;
        let mut before = mem::take(&mut self.entries);
        let mut changed = false;
        for entry in now {
            let key = entry.key();
            let change = match before.remove(&key) {
                Some((change, last)) if last == entry => change,
                _ => {
                    changed = true;
                    next
                }
            };
            self.entries.insert(key, (change, entry));
        }
        changed |= !before.is_empty();
        self.gone.extend(before.into_keys().map(|key| (next, key)));
        while self.gone.len() > GONE
            && let Some((change, _)) = self.gone.pop_front()
        {
            self.forgotten = change;
        }
        if changed {
            self.change = next;
        }
    }

    /// What a caller that holds `known` lacks; none where it lacks nothing.
    fn since(&self, known: Option<Held>, started: At) -> Option<Changes> {
        let held = Held {
            started,
            change: self.change,
        };
        let here = |known: &Held| known.started == started && (self.forgotten..=self.change).contains(&known.change);
        let known = known.filter(here);
        if known == Some(held) {
            return None;
        }
        let from = known.map_or(0, |known| known.change);
        let entries = self.entries.values().filter(|(change, _)| *change > from);
        // An entry that went and came back is among those that are set.
        let gone = self
            .gone
            .iter()
            .filter(|(change, key)| known.is_some() && *change > from && !self.entries.contains_key(key));
        Some(Changes {
            held,
            whole: known.is_none(),
            set: entries.map(|(_, entry)| entry.clone()).collect(),
            gone: gone.map(|(_, key)| key.clone()).collect(),
        })
    }
}

impl<T: Serves<Route = TableRoute, Error = Refusal>> Streams<T> {
    /// The state of `table`, whose changes `room` tells of, in a daemon that started at `started`.
    pub fn of(table: Arc<T>, room: Arc<Room>, started: At) -> Streams<T> {
        Streams {
            table,
            room,
            started,
            state: Mutex::default(),
            waiting: AtomicUsize::new(0),
        }
    }

    fn moved(&self, mailroom: &Mailroom) -> Moved {
        let parts = [Part::Store, Part::Prs, Part::Looks, Part::Unnamed, Part::Answers];
        Moved {
            mail: mailroom.seq(),
            parts: parts.map(|part| self.room.moves(part)),
        }
    }

    /// What is there for a caller that holds `known`, after a new look where something moved.
    fn look(&self, known: Option<Held>) -> Result<Found, Refusal> {
        let mut state = self.state.lock().whole();
        let moved = self.room.read(|mailroom| self.moved(mailroom));
        if let Some((read, ended)) = state.read
            && read != moved
            && let Some(rest) = StreamRoute::PACE.checked_sub(ended.elapsed())
        {
            return Ok(state
                .since(known, self.started)
                .map_or(Found::Soon(rest), Found::Changes));
        }
        if state.read.is_none_or(|(read, _)| read != moved) {
            state.take(Entry::of_table(self.table.serve(())?));
            state.read = Some((moved, Instant::now()));
        }
        Ok(state
            .since(known, self.started)
            .map_or(Found::Nothing(moved), Found::Changes))
    }
}

/// What a look brought one caller.
enum Found {
    /// What it lacks.
    Changes(Changes),
    /// Something moved, and the state is worked out again after this.
    Soon(Duration),
    /// It lacks nothing until something moves on from here.
    Nothing(Moved),
}

impl<T: Serves<Route = TableRoute, Error = Refusal>> Serves for Streams<T> {
    type Route = StreamRoute;
    type Error = Refusal;

    /// What the caller lacks, at once or as soon as there is something, else nothing once the poll ends. Refused once
    /// the changes are heard no more: a state that stands still would pass an old page off as the present one.
    #[expect(
        clippy::disallowed_methods,
        reason = "it sets the pace of the looks; it waits for nothing"
    )]
    fn serve(&self, Stream { known, poll }: Stream) -> Result<Changes, Refusal> {
        let waiting = Waiting::of(&self.waiting, StreamRoute::WAITS).ok_or_else(|| {
            Refusal::new(format!(
                "{} asks wait for the page's changes already; ask again once one ended",
                StreamRoute::WAITS
            ))
        })?;
        let deadline = Instant::now() + poll.min(StreamRoute::POLL);
        let changes = loop {
            if self.room.deaf() {
                return Err(Refusal::new(
                    "the daemon hears no change of the tasks and the sessions any more; its log says why, and a restart \
                     mends it",
                ));
            }
            let left = match self.look(known)? {
                Found::Changes(changes) => break changes,
                Found::Soon(rest) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    thread::sleep(rest.min(left));
                    !left.is_zero()
                }
                Found::Nothing(at) => {
                    let news = |mailroom: &Mailroom| (self.room.deaf() || self.moved(mailroom) != at).then_some(());
                    self.room.wait(deadline, news).is_some()
                }
            };
            // Only a caller that holds the present state waits, so there is one to answer with.
            if let (Some(held), false) = (known, left) {
                break Changes {
                    held,
                    whole: false,
                    set: Vec::new(),
                    gone: Vec::new(),
                };
            }
        };
        drop(waiting);
        Ok(changes)
    }
}
