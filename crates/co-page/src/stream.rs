//! `page.stream`: what the page shows, whole at first, then what changed since its caller's last answer.
//!
//! The state is a set of entries, each with the number of the change that last moved it. A caller names the number it
//! holds and gets every entry with a later one, in its newest form, however many changes it missed. The entries are of a
//! few topics: each is worked out by itself, once something moved that it comes from and while somebody asks for it.

mod topics;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use co_core::daemon::{Route, Serves};
use co_core::{At, MemberName, Refusal, TaskId, Whole as _};
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::room::{Part, Room};
use co_store::order::Subtask;
use serde::{Deserialize, Serialize};

pub use topics::{Source, Topic, Topical};

use crate::follow::{DEAF, Waiting};
use crate::members::Member;
use crate::stream::topics::Moved;
use crate::table::{EpicFacts, RowFacts, Table, TableRow};
use crate::tasks::Bases;

/// How many entries that went are remembered. Whoever was away for more gets the whole.
const GONE: usize = 1000;
/// How many times as long as it took to work out a topic rests, so that it takes a fifth of a processor at most. A change
/// that comes meanwhile waits for the end of it.
const RESTS: u32 = 4;
/// How soon a topic that failed is tried again, where nothing of it moves before.
const AGAIN: Duration = Duration::from_secs(5);

/// `page.stream`: the entries that changed since the caller's last answer.
pub struct StreamRoute;

impl StreamRoute {
    /// The longest one ask waits, so a caller that went away holds the daemon's thread no longer.
    pub const POLL: Duration = Duration::from_secs(60);
    /// How many asks wait at once; one more is refused.
    pub const WAITS: usize = 8;
    /// A topic is worked out no sooner than this after the last time, so changes in a row reach the pages as one.
    pub const PACE: Duration = Duration::from_millis(150);
}

impl Route for StreamRoute {
    const NAME: &'static str = "page.stream";
    type Ask = Stream;
    type Answer = Changes;
    const WRITES: bool = false;
}

/// One `page.stream` poll.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stream {
    /// What the caller holds; none before its first answer.
    pub known: Option<Held>,
    /// What it asks for; all there is where it names none.
    pub topics: Option<BTreeSet<Topic>>,
    /// How long it may wait, at most [`StreamRoute::POLL`].
    pub poll: Duration,
}

/// Which state a caller holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// When the daemon started: the numbers of another daemon say nothing of this one's.
    pub started: At,
    /// The number of the last change in it.
    pub change: u64,
    /// What it is about: whoever asks for other topics gets the whole of those.
    pub topics: BTreeSet<Topic>,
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
    /// The standing members, by role then name.
    Staff(Vec<MemberName>),
    /// A member now.
    Member(Box<Member>),
    /// This topic could not be read: what else is held of it is old, or missing.
    Unread(Topic),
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
    /// [`Entry::Staff`].
    Staff,
    /// The [`Entry::Member`] of this name.
    Member(MemberName),
    /// The [`Entry::Unread`] of this topic.
    Unread(Topic),
}

impl Key {
    /// What the entry is about.
    fn topic(&self) -> Topic {
        match self {
            Key::Table | Key::Order | Key::Epic(_) | Key::Row(_) => Topic::Table,
            Key::Staff | Key::Member(_) => Topic::Staff,
            Key::Unread(topic) => *topic,
        }
    }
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
            Entry::Staff(_) => Key::Staff,
            Entry::Member(member) => Key::Member(member.name.clone()),
            Entry::Unread(topic) => Key::Unread(*topic),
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

/// The `page.stream` route's handler, over the sources of its topics.
pub struct Streams {
    sources: Vec<Arc<dyn Source>>,
    room: Arc<Room>,
    started: At,
    state: Mutex<State>,
    waiting: AtomicUsize,
}

/// When a topic was last worked out.
struct Read {
    /// The moves before that, so a change meanwhile is not taken for read.
    moved: Moved,
    /// It rests until then, whatever moves.
    rests: Instant,
    /// It is worked out again then, though nothing moves.
    again: Option<Instant>,
}

impl Read {
    /// When it is worked out next, where its moves are `moved` now; none until something moves.
    fn next(&self, moved: &Moved) -> Option<Instant> {
        if self.moved == *moved {
            self.again
        } else {
            Some(self.rests)
        }
    }
}

/// What the page shows of one topic.
#[derive(Default)]
struct Kept {
    /// Each entry with the number of the change that last moved it.
    entries: BTreeMap<Key, (u64, Entry)>,
    read: Option<Read>,
}

/// What the page shows, each topic worked out while somebody asks for it.
#[derive(Default)]
struct State {
    topics: BTreeMap<Topic, Kept>,
    /// The entries that went, with the number of that change, the earliest first.
    gone: VecDeque<(u64, Key)>,
    /// The number of the last change; the first state is the first change.
    change: u64,
    /// The last change of which an entry that went is forgotten: whoever holds an earlier state gets the whole.
    forgotten: u64,
    /// How often that moved which the page never shows, by the state's age.
    unnamed: Option<u64>,
}

impl State {
    /// Forgets all of it where what the page never shows moved: nothing worked out before may stay with a caller, also
    /// where a topic can't be read now.
    fn shows(&mut self, unnamed: u64) {
        if self.unnamed.replace(unnamed).is_some_and(|before| before != unnamed) {
            let change = self.change + 1;
            *self = State {
                change,
                forgotten: change,
                unnamed: self.unnamed,
                ..State::default()
            };
        }
    }

    /// Takes `now` for all of `topic`.
    fn take(&mut self, topic: Topic, now: Vec<Entry>) {
        let next = self.change + 1;
        let kept = self.topics.entry(topic).or_default();
        let mut before = mem::take(&mut kept.entries);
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
            kept.entries.insert(key, (change, entry));
        }
        changed |= !before.is_empty();
        // One that came back is among the entries again.
        self.gone.retain(|(_, key)| !kept.entries.contains_key(key));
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

    /// Works out what `source` tells, whose moves are `moved`. Where that fails, what is held of it stays and is called
    /// unread.
    fn read(&mut self, source: &dyn Source, moved: Moved) {
        let topic = source.topic();
        let began = Instant::now();
        let read = source.entries();
        let ended = Instant::now();
        let failed = read.is_err();
        let entries = read.unwrap_or_else(|error| {
            let kept = self.topics.entry(topic).or_default();
            if !kept.entries.contains_key(&Key::Unread(topic)) {
                tracing::warn!(?topic, %error, "page.stream: a topic does not read");
            }
            let held = kept.entries.values().map(|(_, entry)| entry.clone());
            held.filter(|entry| !matches!(entry, Entry::Unread(_)))
                .chain([Entry::Unread(topic)])
                .collect()
        });
        self.take(topic, entries);
        self.topics.entry(topic).or_default().read = Some(Read {
            moved,
            rests: ended + StreamRoute::PACE.max((ended - began) * RESTS),
            again: failed.then(|| ended + AGAIN),
        });
    }

    /// What a caller that asks for the topics of `held` and holds `known` lacks; none where it lacks nothing.
    fn since(&self, known: Option<&Held>, held: &Held) -> Option<Changes> {
        let here = |known: &&Held| {
            known.started == held.started
                && known.topics == held.topics
                && (self.forgotten..=self.change).contains(&known.change)
        };
        let known = known.filter(here);
        let from = known.map_or(0, |known| known.change);
        let asked = self.topics.iter().filter(|(topic, _)| held.topics.contains(topic));
        let entries = asked.flat_map(|(_, kept)| kept.entries.values());
        let set: Vec<Entry> = entries
            .filter(|(change, _)| *change > from)
            .map(|(_, entry)| entry.clone())
            .collect();
        let gone = self
            .gone
            .iter()
            .filter(|(change, key)| known.is_some() && *change > from && held.topics.contains(&key.topic()));
        let gone: Vec<Key> = gone.map(|(_, key)| key.clone()).collect();
        let lacks = known.is_none() || !set.is_empty() || !gone.is_empty();
        lacks.then(|| Changes {
            held: held.clone(),
            whole: known.is_none(),
            set,
            gone,
        })
    }
}

/// How often that moved which some topics come from.
#[derive(PartialEq, Eq)]
struct Marks {
    /// What the page never shows.
    unnamed: u64,
    /// Each topic's own, in the order of the sources.
    topics: Vec<Moved>,
}

/// What a look brought one caller.
enum Found {
    /// What it lacks.
    Changes(Changes),
    /// It lacks nothing, and holds this now, until something moves on from `marks` or a topic is worked out again at
    /// `next`.
    Nothing {
        held: Held,
        marks: Marks,
        next: Option<Instant>,
    },
}

impl Streams {
    /// The state of what `sources` tell, whose changes `room` tells of, in a daemon that started at `started`.
    pub fn of(sources: Vec<Arc<dyn Source>>, room: Arc<Room>, started: At) -> Streams {
        Streams {
            sources,
            room,
            started,
            state: Mutex::default(),
            waiting: AtomicUsize::new(0),
        }
    }

    /// The sources of `topics`, all where it names none.
    fn asked(&self, topics: Option<&BTreeSet<Topic>>) -> Vec<&dyn Source> {
        let asked = |source: &&dyn Source| topics.is_none_or(|topics| topics.contains(&source.topic()));
        self.sources.iter().map(|source| &**source).filter(asked).collect()
    }

    fn marks(&self, sources: &[&dyn Source], mailroom: &Mailroom) -> Marks {
        Marks {
            unnamed: self.room.moves(Part::Unnamed),
            topics: sources
                .iter()
                .map(|source| source.moved(&self.room, mailroom))
                .collect(),
        }
    }

    /// What is there of `sources` for a caller that holds `known`, after a new look at each where something moved.
    fn look(&self, sources: &[&dyn Source], known: Option<&Held>) -> Found {
        let mut state = self.state.lock().whole();
        let marks = self.room.read(|mailroom| self.marks(sources, mailroom));
        state.shows(marks.unnamed);
        let mut next = None;
        for (source, moved) in sources.iter().zip(&marks.topics) {
            let read = state.topics.get(&source.topic()).and_then(|kept| kept.read.as_ref());
            match read.map(|read| read.next(moved)) {
                Some(None) => {}
                Some(Some(at)) if at > Instant::now() => next = next.into_iter().chain([at]).min(),
                Some(Some(_)) | None => state.read(*source, moved.clone()),
            }
        }
        let held = Held {
            started: self.started,
            change: state.change,
            topics: sources.iter().map(|source| source.topic()).collect(),
        };
        match state.since(known, &held) {
            Some(changes) => Found::Changes(changes),
            None => Found::Nothing { held, marks, next },
        }
    }
}

impl Serves for Streams {
    type Route = StreamRoute;
    type Error = Refusal;

    /// What the caller lacks, at once or as soon as there is something, else nothing once the poll ends. Refused once
    /// the changes are heard no more.
    fn serve(&self, Stream { known, topics, poll }: Stream) -> Result<Changes, Refusal> {
        let waiting = Waiting::of(&self.waiting, StreamRoute::WAITS)?;
        let deadline = Instant::now() + poll.min(StreamRoute::POLL);
        let sources = self.asked(topics.as_ref());
        let changes = loop {
            if self.room.deaf() {
                return Err(Refusal::new(DEAF));
            }
            let (held, marks, next) = match self.look(&sources, known.as_ref()) {
                Found::Changes(changes) => break changes,
                Found::Nothing { held, marks, next } => (held, marks, next),
            };
            let until = next.map_or(deadline, |next| next.min(deadline));
            let news =
                |mailroom: &Mailroom| (self.room.deaf() || self.marks(&sources, mailroom) != marks).then_some(());
            if self.room.wait(until, news).is_none() && until == deadline {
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
