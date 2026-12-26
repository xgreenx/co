//! `page.stream`: what the page shows, whole at first, then what changed since its caller's last answer.
//!
//! The state is a set of entries, each with the number of the change that last moved it. A caller names the number it
//! holds and gets every entry with a later one, in its newest form, however many changes it missed. The entries are of a
//! few topics: each is worked out by itself, once something moved that it comes from and while somebody asks for it.

mod topics;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    mem,
    ops,
    sync::{
        Arc,
        Mutex,
        atomic::AtomicUsize,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Clock,
    MemberName,
    Refusal,
    TaskId,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_disk::KindName;
use co_messages::messages::{
    mailroom::Mailroom,
    room::{
        Part,
        Room,
    },
};
use co_shown::Line;
use co_store::order::Subtask;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

pub use topics::{
    OpenWork,
    Source,
    Told,
    Topic,
    Topical,
};

use crate::{
    disk::{
        DiskFacts,
        ShownKind,
    },
    follow::{
        DEAF,
        Waiting,
    },
    link::PrLink,
    mail::TaskMail,
    members::Member,
    merges::{
        HeldRequest,
        MergedRequest,
        Switched,
    },
    runs::{
        QueuedRun,
        Tested,
    },
    stream::topics::Moved,
    table::{
        EpicFacts,
        RowFacts,
        Table,
        TableRow,
    },
    tasks::{
        Bases,
        Decided,
        OpenPr,
        RowMore,
        Standing,
        TaskLists,
        TaskMore,
    },
    waits::{
        WaitingBlocker,
        WaitingItem,
        WaitingList,
        WaitingRef,
    },
};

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
    /// How many asks wait at once; one more is refused. A page in view keeps two, and one that a page broke off, as it was
    /// hidden or a press was answered, keeps its place until its topics change or its wait ends.
    pub const WAITS: usize = 24;
    /// A topic is worked out no sooner than this after the last time, so changes in a row reach the pages as one.
    pub const PACE: Duration = Duration::from_millis(150);
}

impl Route for StreamRoute {
    const NAME: &'static str = "page.stream";
    type Ask = Stream;
    type Answer = Answer;
    const WRITES: bool = false;
}

/// One `page.stream` poll.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stream {
    /// What the caller holds; none before its first answer.
    pub known: Option<Held>,
    /// What it asks for.
    pub topics: BTreeSet<Topic>,
    /// How long it may wait, at most [`StreamRoute::POLL`].
    pub poll: Duration,
    /// Whether its topics are worked out after it came, though they rest: for a caller that changed something itself, and
    /// may show nothing from before that.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub anew: bool,
    /// Whether the answer is [`Answer::ByTopic`].
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub by_topic: bool,
}

/// Which state a caller holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// When the daemon started: the numbers of another daemon say nothing of this one's.
    pub started: At,
    /// The number of the last change in it.
    pub change: u64,
    /// What it is about.
    pub topics: BTreeSet<Topic>,
}

/// What a caller has to change in what it holds. Nothing, where the poll ended without a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    /// For all its topics as one: whoever asks for other topics than it holds gets the whole of those. What
    /// [`Entry::Decided`] and [`Entry::Requests`] tell stands in the [`Entry::Epic`].
    Together(Changes),
    /// Each topic by itself.
    ByTopic(TopicChanges),
}

impl Answer {
    /// For a caller that lacks nothing, and holds `held` now.
    fn unchanged(held: Held, by_topic: bool) -> Answer {
        if by_topic {
            Answer::ByTopic(TopicChanges {
                held,
                topics: BTreeMap::new(),
            })
        } else {
            Answer::Together(Changes {
                held,
                whole: false,
                set: Vec::new(),
                gone: Vec::new(),
            })
        }
    }
}

/// What changed in each topic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicChanges {
    /// What the caller holds after them. A topic that it no longer names goes.
    pub held: Held,
    /// The topics in which something changed, and those that the caller held nothing of.
    pub topics: BTreeMap<Topic, TopicChange>,
}

/// What changed in one topic.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicChange {
    /// Whether it is the whole topic, so that whatever else the caller holds of it goes.
    pub whole: bool,
    /// The entries that are new or other than before.
    pub set: Vec<Entry>,
    /// The entries that are no more.
    pub gone: Vec<Key>,
}

/// What a caller has to change in the state of all its topics.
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
    Epic(Box<StreamEpic>),
    /// An unfinished row.
    Row(Box<StreamRow>),
    /// When an open task's log last grew: it does with each event, so the task's [`Entry::Epic`] stays out of it.
    Last(TaskLast),
    /// The owner's decisions in an open task: there are too many to come again with each change of the task.
    Decided(TaskDecided),
    /// The open requests of an open task.
    Requests(TaskRequests),
    /// The standing members, by role then name.
    Staff(Vec<MemberName>),
    /// A member now.
    Member(Box<Member>),
    /// What holds for all test runs.
    Runs(RunsHead),
    /// When GitHub was last asked for the checks of each request in an [`Entry::Tested`], which each look at it renews.
    TestsRead(Vec<TestsRead>),
    /// An open request by its checks on GitHub.
    Tested(Box<Tested>),
    /// A run of this machine's queue, until [`RunsHead::hours`] after its end; one that is older may stay until another
    /// run moves.
    Run(Box<QueuedRun>),
    /// What holds for all merges.
    Merges(MergesHead),
    /// A request on hold by a member.
    Hold(HeldRequest),
    /// A request whose merge the daemon started by itself.
    Merged(MergedRequest),
    /// What the owner has not read in a task; none for one where everything is.
    Mail(TaskMail),
    /// What waits for the owner, in its order.
    Waits(WaitsHead),
    /// An item of the owner's list, also one that is put off.
    Item(Box<WaitingItem>),
    /// A blocker that waits for the owner.
    Blocker(Box<WaitingBlocker>),
    /// A list whose items run one after the other.
    Pressed(WaitingList),
    /// How the disk stood at the last look.
    Disk(Box<DiskFacts>),
    /// What could go from the disk, of one kind.
    DiskKind(Box<ShownKind>),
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
    /// The [`Entry::Last`] of this task.
    Last(TaskId),
    /// The [`Entry::Decided`] of this task.
    Decided(TaskId),
    /// The [`Entry::Requests`] of this task.
    Requests(TaskId),
    /// [`Entry::Staff`].
    Staff,
    /// The [`Entry::Member`] of this name.
    Member(MemberName),
    /// [`Entry::Runs`].
    Runs,
    /// [`Entry::TestsRead`].
    TestsRead,
    /// The [`Entry::Tested`] of this request.
    Tested(PrLink),
    /// The [`Entry::Run`] of this number.
    Run(u64),
    /// [`Entry::Merges`].
    Merges,
    /// The [`Entry::Hold`] of this request since then, by this member.
    Hold(PrLink, At, Option<MemberName>),
    /// The [`Entry::Merged`] of this request at that time.
    Merged(PrLink, At),
    /// The [`Entry::Mail`] of this task.
    Mail(TaskId),
    /// [`Entry::Waits`].
    Waits,
    /// The [`Entry::Item`] of this number.
    Item(u32),
    /// The [`Entry::Blocker`] of this name.
    Blocker(WaitingRef),
    /// The [`Entry::Pressed`] of this number.
    Pressed(u32),
    /// [`Entry::Disk`].
    Disk,
    /// The [`Entry::DiskKind`] of this kind.
    DiskKind(KindName),
    /// The [`Entry::Unread`] of this topic.
    Unread(Topic),
}

impl Key {
    /// What the entry is about.
    fn topic(&self) -> Topic {
        match self {
            Key::Table
            | Key::Order
            | Key::Epic(_)
            | Key::Row(_)
            | Key::Last(_)
            | Key::Decided(_)
            | Key::Requests(_) => Topic::Table,
            Key::Staff | Key::Member(_) => Topic::Staff,
            Key::Runs | Key::TestsRead | Key::Tested(_) | Key::Run(_) => Topic::Runs,
            Key::Merges | Key::Hold(..) | Key::Merged(..) => Topic::Merges,
            Key::Mail(_) => Topic::Mail,
            Key::Waits | Key::Item(_) | Key::Blocker(_) | Key::Pressed(_) => Topic::Waits,
            Key::Disk | Key::DiskKind(_) => Topic::Disk,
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
    /// The tasks that lack a part, as a file of theirs or the log of the owner's decisions cannot be read.
    pub partly_in: Vec<TaskId>,
}

/// An open task and the order of its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamEpic {
    /// What it is.
    #[serde(flatten)]
    pub facts: EpicFacts,
    /// What else it is; none where the task came or went between the two reads, and the next look tells.
    pub more: Option<EpicMore>,
    /// Its unfinished rows in their order. One the page never shows is none, so each stands at its place.
    pub rows: Vec<Option<Subtask>>,
}

/// What an open task is beyond its [`EpicFacts`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpicMore {
    /// What the table does not say of it.
    #[serde(flatten)]
    pub more: TaskMore,
    /// What is listed of it; none in an [`Answer::ByTopic`], where each list is an entry.
    #[serde(flatten)]
    pub lists: Option<TaskLists>,
}

/// The owner's decisions in an open task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDecided {
    /// The task.
    pub task: TaskId,
    /// Those recorded in it or holding for it, less those that are over, the last said first.
    pub decisions: Vec<Decided>,
}

/// The open requests of an open task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRequests {
    /// The task.
    pub task: TaskId,
    /// They, in the order linked.
    pub prs: Vec<OpenPr>,
}

/// When an open task's log last grew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLast {
    /// The task.
    pub task: TaskId,
    /// When.
    pub last: At,
}

/// An unfinished row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamRow {
    /// What it is.
    #[serde(flatten)]
    pub facts: RowFacts,
    /// What else it is; none as for a [`StreamEpic`].
    pub more: Option<RowMore>,
}

/// What holds for all test runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunsHead {
    /// How many hours back the runs go.
    pub hours: i64,
    /// Whether this machine's queue reads.
    pub queue: bool,
}

/// When GitHub was last asked for the checks of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestsRead {
    /// The request.
    pub pr: PrLink,
    /// When.
    pub read: At,
}

/// What holds for all merges.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergesHead {
    /// The last switch of merging by itself, which is off before the first.
    pub switched: Option<Switched>,
    /// The repositories in which a complete request merges by itself while that is on; none where the settings do not
    /// read.
    pub repos: Option<Vec<Line>>,
    /// How many more holds there are, whose requests the page never shows.
    pub hidden: usize,
    /// How many days back the merges go.
    pub merged_days: i64,
    /// How many older ones merged that no entry tells.
    pub merged_more: usize,
    /// How many more there are, whose requests the page never shows.
    pub merged_hidden: usize,
}

/// What waits for the owner, in its order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitsHead {
    /// The items, by their numbers.
    pub items: Vec<u32>,
    /// The blockers.
    pub blockers: Vec<WaitingRef>,
    /// The lists whose items run one after the other, by their numbers.
    pub lists: Vec<u32>,
    /// How many more there are that the page never shows.
    pub hidden: usize,
    /// The items put off, the next one back first.
    pub later: Vec<OffUntil>,
    /// How many more are put off that the page never shows.
    pub later_hidden: usize,
    /// How many tasks do not read, whose blockers are missing.
    pub unread: usize,
}

/// An item that is put off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffUntil {
    /// Its number.
    pub item: u32,
    /// When it comes back.
    pub until: At,
}

impl StreamEpic {
    /// The same with its `lists` in it.
    fn with(&self, lists: Option<(&TaskRequests, &TaskDecided)>) -> StreamEpic {
        let mut epic = self.clone();
        if let Some(more) = &mut epic.more {
            more.lists = lists.map(|(requests, decided)| TaskLists {
                prs: requests.prs.clone(),
                decisions: decided.decisions.clone(),
            });
        }
        epic
    }
}

impl Entry {
    /// What names it.
    pub fn key(&self) -> Key {
        match self {
            Entry::Table(_) => Key::Table,
            Entry::Order(_) => Key::Order,
            Entry::Epic(epic) => Key::Epic(epic.facts.id.clone()),
            Entry::Row(row) => Key::Row(row.facts.key.clone()),
            Entry::Last(last) => Key::Last(last.task.clone()),
            Entry::Decided(decided) => Key::Decided(decided.task.clone()),
            Entry::Requests(requests) => Key::Requests(requests.task.clone()),
            Entry::Staff(_) => Key::Staff,
            Entry::Member(member) => Key::Member(member.name.clone()),
            Entry::Runs(_) => Key::Runs,
            Entry::TestsRead(_) => Key::TestsRead,
            Entry::Tested(tested) => Key::Tested(tested.pr.clone()),
            Entry::Run(run) => Key::Run(run.id),
            Entry::Merges(_) => Key::Merges,
            Entry::Hold(held) => Key::Hold(held.pr.clone(), held.since, held.by.clone()),
            Entry::Merged(merged) => Key::Merged(merged.pr.clone(), merged.at),
            Entry::Mail(mail) => Key::Mail(mail.task.clone()),
            Entry::Waits(_) => Key::Waits,
            Entry::Item(item) => Key::Item(item.n),
            Entry::Blocker(blocker) => Key::Blocker(blocker.blocker.clone()),
            Entry::Pressed(list) => Key::Pressed(list.list),
            Entry::Disk(_) => Key::Disk,
            Entry::DiskKind(kind) => Key::DiskKind(kind.kind),
            Entry::Unread(topic) => Key::Unread(*topic),
        }
    }

    /// Those of `table`, each with what `open` says beyond it.
    fn of_table(table: Table, open: Standing) -> Vec<Entry> {
        let partly_in = open
            .unread_in
            .into_iter()
            .filter(|task| !table.unread_in.contains(task));
        let partly_in = partly_in.collect();
        let mut tasks = BTreeMap::new();
        let mut more_of = BTreeMap::new();
        for task in open.tasks {
            tasks.insert(task.id, (task.last, task.more, task.lists));
            more_of.extend(
                task.rows
                    .into_iter()
                    .filter_map(|row| Some((row.key?, row.more))),
            );
        }
        let head = Head {
            epics: Entry::placed(
                table.epics.iter().map(|epic| (epic.place, &epic.facts.id)),
            ),
            hidden: table.hidden,
            bases: table.bases,
            unread_in: table.unread_in,
            partly_in,
        };
        let rows = || table.epics.iter().flat_map(|epic| &epic.rows);
        let order = Entry::placed(rows().map(|row| (row.global, &row.facts.key)));
        let mut entries = vec![Entry::Table(head), Entry::Order(order)];
        for epic in table.epics {
            let rows =
                Entry::placed(epic.rows.iter().map(|row| (row.place, &row.facts.key)));
            let task = epic.facts.id.clone();
            let more =
                tasks
                    .remove(&task)
                    .map(|(last, more, TaskLists { prs, decisions })| {
                        entries.extend([
                            Entry::Last(TaskLast {
                                task: task.clone(),
                                last,
                            }),
                            Entry::Decided(TaskDecided {
                                task: task.clone(),
                                decisions,
                            }),
                            Entry::Requests(TaskRequests { task, prs }),
                        ]);
                        EpicMore { more, lists: None }
                    });
            entries.push(Entry::Epic(Box::new(StreamEpic {
                more,
                facts: epic.facts,
                rows,
            })));
            for TableRow { facts, .. } in epic.rows {
                let more = more_of.remove(&facts.key);
                entries.push(Entry::Row(Box::new(StreamRow { facts, more })));
            }
        }
        entries
    }

    /// Each key at its place, counted from 1; one without a place stands behind the last.
    fn placed<'k, K: Clone + 'k>(
        keys: impl Iterator<Item = (Option<usize>, &'k K)>,
    ) -> Vec<Option<K>> {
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
    clock: Arc<dyn Clock + Send + Sync>,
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

impl Kept {
    /// The entries that moved after the change `from`.
    fn after(&self, from: u64) -> Vec<Entry> {
        let moved = self.entries.values().filter(|(change, _)| *change > from);
        moved.map(|(_, entry)| entry.clone()).collect()
    }

    /// The same, with the lists of each task in its [`Entry::Epic`].
    fn joined_after(&self, from: u64) -> Vec<Entry> {
        let joined = self
            .entries
            .values()
            .filter_map(|(change, entry)| match entry {
                Entry::Decided(_) | Entry::Requests(_) => None,
                Entry::Epic(epic) => {
                    let lists = self.lists(&epic.facts.id);
                    let last = lists.map_or(*change, |(moved, ..)| moved.max(*change));
                    (last > from).then(|| {
                        Entry::Epic(Box::new(epic.with(lists.map(|(_, lists)| lists))))
                    })
                }
                entry => (*change > from).then(|| entry.clone()),
            });
        joined.collect()
    }

    /// The lists of `task`, with the change that last moved one; none where the task is read by half.
    fn lists(&self, task: &TaskId) -> Option<(u64, (&TaskRequests, &TaskDecided))> {
        let (listed, Entry::Requests(requests)) =
            self.entries.get(&Key::Requests(task.clone()))?
        else {
            return None;
        };
        let (said, Entry::Decided(decided)) =
            self.entries.get(&Key::Decided(task.clone()))?
        else {
            return None;
        };
        Some((*listed.max(said), (requests, decided)))
    }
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
        if self
            .unnamed
            .replace(unnamed)
            .is_some_and(|before| before != unnamed)
        {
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
    fn read(&mut self, source: &dyn Source, moved: Moved, clock: &dyn Clock) {
        let topic = source.topic();
        let began = Instant::now();
        let read = source.tell();
        let ended = Instant::now();
        let rests = ended + StreamRoute::PACE.max((ended - began) * RESTS);
        let again = match &read {
            Ok(told) => told.next.and_then(|next| {
                let until = Timestamp::from(next).duration_since(clock.now());
                let at = ended.checked_add(until.try_into().unwrap_or_default())?;
                Some(at.max(rests))
            }),
            Err(_) => Some(ended + AGAIN),
        };
        let entries = read.map(|told| told.entries).unwrap_or_else(|error| {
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
            rests,
            again,
        });
    }

    /// What a caller that asks for the topics of `held` and holds `known` lacks; none where it lacks nothing.
    fn since(&self, known: Option<&Held>, held: &Held, by_topic: bool) -> Option<Answer> {
        // Numbers of this daemon, none from before an entry that is forgotten.
        let here = |known: &&Held| {
            known.started == held.started
                && (self.forgotten..=self.change).contains(&known.change)
        };
        let known = known.filter(here);
        if by_topic {
            self.each_since(known, held).map(Answer::ByTopic)
        } else {
            self.all_since(known.filter(|known| known.topics == held.topics), held)
                .map(Answer::Together)
        }
    }

    /// The same for each topic by itself.
    fn each_since(&self, known: Option<&Held>, held: &Held) -> Option<TopicChanges> {
        let changes = self.asked(held).map(|(topic, kept)| {
            let from = known.filter(|known| known.topics.contains(topic));
            let from = from.map(|known| known.change);
            let gone = self.gone_after(from).filter(|key| key.topic() == *topic);
            let change = TopicChange {
                whole: from.is_none(),
                set: kept.after(from.unwrap_or(0)),
                gone: gone.cloned().collect(),
            };
            (*topic, change)
        });
        let topics: BTreeMap<Topic, TopicChange> = changes
            .filter(|(_, change)| {
                change.whole || !change.set.is_empty() || !change.gone.is_empty()
            })
            .collect();
        (!topics.is_empty()).then(|| TopicChanges {
            held: held.clone(),
            topics,
        })
    }

    /// The same for all topics as one, of which it holds all or nothing.
    fn all_since(&self, known: Option<&Held>, held: &Held) -> Option<Changes> {
        let from = known.map(|known| known.change);
        let asked = self.asked(held);
        let set: Vec<Entry> = asked
            .flat_map(|(_, kept)| kept.joined_after(from.unwrap_or(0)))
            .collect();
        let gone = self.gone_after(from).filter(|key| {
            held.topics.contains(&key.topic())
                && !matches!(key, Key::Decided(_) | Key::Requests(_))
        });
        let gone: Vec<Key> = gone.cloned().collect();
        let lacks = from.is_none() || !set.is_empty() || !gone.is_empty();
        lacks.then(|| Changes {
            held: held.clone(),
            whole: from.is_none(),
            set,
            gone,
        })
    }

    /// What is kept of the topics of `held`.
    fn asked(&self, held: &Held) -> impl Iterator<Item = (&Topic, &Kept)> {
        self.topics
            .iter()
            .filter(|(topic, _)| held.topics.contains(topic))
    }

    /// The entries that went after the change `from`; none for a caller that held nothing.
    fn gone_after(&self, from: Option<u64>) -> impl Iterator<Item = &Key> {
        let gone = self.gone.iter();
        gone.filter(move |(change, _)| from.is_some_and(|from| *change > from))
            .map(|(_, key)| key)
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
    Changes(Answer),
    /// It lacks nothing, and holds this now, until something moves on from `marks` or a topic is worked out again at
    /// `next`.
    Nothing {
        held: Held,
        marks: Marks,
        next: Option<Instant>,
    },
}

impl Streams {
    /// The state of what `sources` tell, whose changes `room` tells of, in a daemon that starts now by `clock`.
    pub fn of(
        sources: Vec<Arc<dyn Source>>,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Streams {
        Streams {
            sources,
            room,
            started: clock.now().into(),
            clock,
            state: Mutex::default(),
            waiting: AtomicUsize::new(0),
        }
    }

    /// The sources of `topics`.
    fn asked(&self, topics: &BTreeSet<Topic>) -> Vec<&dyn Source> {
        let sources = self.sources.iter().map(|source| &**source);
        sources
            .filter(|source| topics.contains(&source.topic()))
            .collect()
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

    /// What is there of `sources`, the topics of `ask`, for its caller, after a new look at each where something moved.
    fn look(&self, sources: &[&dyn Source], ask: &Stream) -> Found {
        let mut state = self.state.lock().whole();
        let marks = self.room.read(|mailroom| self.marks(sources, mailroom));
        state.shows(marks.unnamed);
        let mut next = None;
        for (source, moved) in sources.iter().zip(&marks.topics) {
            let read = state
                .topics
                .get(&source.topic())
                .and_then(|kept| kept.read.as_ref());
            match read.filter(|_| !ask.anew).map(|read| read.next(moved)) {
                Some(None) => {}
                Some(Some(at)) if at > Instant::now() => {
                    next = next.into_iter().chain([at]).min()
                }
                Some(Some(_)) | None => state.read(*source, moved.clone(), &*self.clock),
            }
        }
        let held = Held {
            started: self.started,
            change: state.change,
            topics: sources.iter().map(|source| source.topic()).collect(),
        };
        match state.since(ask.known.as_ref(), &held, ask.by_topic) {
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
    fn serve(&self, mut ask: Stream) -> Result<Answer, Refusal> {
        let waiting = Waiting::of(&self.waiting, StreamRoute::WAITS)?;
        let deadline = Instant::now() + ask.poll.min(StreamRoute::POLL);
        let sources = self.asked(&ask.topics);
        let answer = loop {
            if self.room.deaf() {
                return Err(Refusal::new(DEAF));
            }
            let (held, marks, next) = match self.look(&sources, &ask) {
                Found::Changes(answer) => break answer,
                Found::Nothing { held, marks, next } => (held, marks, next),
            };
            ask.anew = false;
            let until = next.map_or(deadline, |next| next.min(deadline));
            let news = |mailroom: &Mailroom| {
                (self.room.deaf() || self.marks(&sources, mailroom) != marks)
                    .then_some(())
            };
            if self.room.wait(until, news).is_none() && until == deadline {
                break Answer::unchanged(held, ask.by_topic);
            }
        };
        drop(waiting);
        Ok(answer)
    }
}
