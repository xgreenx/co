//! The one place that offers a plan row: each free row that nobody could take at the last pass and somebody can now.
//! The owners of a row that waits no more hear what came, and a task's lead hears which of its rows ended and which
//! wait for something that never comes, or are held for something that ended. An ask parked until such a thing comes
//! back to its member's queue.
//!
//! A word at a row waits there until somebody works on it, so it starts nobody's turn: an open row that names one member
//! alone calls that member's chat or launcher, once for each time the row opens and one row at a time, while the member waits
//! for a message and has no piece in work.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    path::PathBuf,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Body,
    CompanyRoles,
    FileStamp,
    Finished,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    StaffLimits,
    TaskId,
};
use co_ledger::decisions::{
    KeptLedger,
    OrderWords,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::{
            Matter,
            Sent,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
};
use co_store::{
    Need,
    Needed,
    Points,
    Row,
    RowState,
    Stands,
    Wait,
    Waits,
    What,
    action::Action,
    holds_name,
    large_row::LargeRow,
    order::{
        OrderError,
        Orders,
        Places,
        Subtask,
    },
    raised::{
        Answer,
        TaskQuestions,
        TellsQuestions as _,
    },
    roster::{
        Absent,
        Hold,
        Member,
        Roster,
        RosterError,
    },
    settings::{
        Settings,
        SettingsSet,
    },
    steps::Listed,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        TaskFile,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::duty::{
    Duty,
    News,
    STORE_REST,
    Tell,
    To,
};

/// The duty's name.
pub const NAME: &str = "resolved";

/// How long the duty sleeps where nothing it hears of brings a pass.
const PACE: Duration = Duration::from_secs(60 * 60);
/// How long one wait for a change of the store lasts.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// How soon the duty looks again whether a member that a row is to call can begin: no event tells of a launcher or a chat.
const LOOK: SignedDuration = SignedDuration::from_mins(1);
/// How long a new large row may stand without a design before its lead hears of it: the command that writes the row opens the
/// design after it, and links that last.
const DESIGN_OPENS: SignedDuration = SignedDuration::from_mins(3);

/// Whom an offer of a free row reaches.
pub enum Offer {
    /// These hear it, one or more.
    Told(Vec<Tell>),
    /// Nobody by itself: as many as may hear of it at a time have it beside another row that they hear of now.
    Beside,
    /// Nobody now: one or more who can take it and did not hear of it only end a turn, or heard of enough others now.
    Later,
    /// Nobody more: each who can take it heard of it, has another piece in work, was put to rest, is stopped or waits for a
    /// person's answer.
    Exhausted,
    /// No member of the staff can ever take it, with why, where there is more to say.
    Nobody(Option<String>),
}

/// A free row that somebody can take now.
pub struct Vacancy<'l> {
    /// Its task.
    pub task: &'l Task,
    /// The row.
    pub row: &'l Row,
    /// The member who had it when it came free, by name.
    pub had: Option<&'l str>,
    /// The sessions of the members who heard of it already: none of them hears of it again.
    pub heard: BTreeSet<String>,
}

/// Offers free rows to the members who can take them.
pub trait Offering: Send + 'static {
    /// The offer of each of `rows` now, in their order: each to every idle member who can take it.
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal>;

    /// Whether a row without steps is offered to nobody.
    fn asks_steps(&self) -> bool;

    /// Whether a row that does not say which features it serves is offered to nobody.
    fn asks_feature(&self) -> Result<bool, Refusal>;

    /// The sessions of those of `members` that a message starts now: no turn runs there, and no person stopped it.
    fn startable(&self, members: &[&Member]) -> Result<BTreeSet<String>, Refusal>;

    /// Why a take refuses `member` the open `row` of `task`, which names it; none where it gives it.
    fn refusal(&self, task: &Task, row: &Row, member: &Member) -> Option<Refusal>;

    /// The sessions of the members of `roster` who have a row in work that they took, one that waits for its run too.
    fn at_work(&self, roster: &Roster) -> Result<BTreeSet<String>, Refusal>;

    /// Writes down that the readers of `tells` heard of the rows that these name, so that the end of a turn names none of them
    /// again. Only what went out comes here.
    fn heard(&self, tells: &[&Tell]);
}

/// The duty: one pass at each change of an open task's plan.
pub struct Resolved<O> {
    /// The tasks' plans, orders and roster.
    pub store: Arc<ReadStore>,
    /// The kept task index shared across the daemon.
    pub staff: Arc<KeptStaff>,
    /// The settings, which say who is off.
    pub settings: Settings,
    /// Counts the changes of the store.
    pub room: Arc<Room>,
    /// Who hears of a free row.
    pub offers: O,
    /// The `co` that a call's take line names.
    pub co: PathBuf,
    /// When it looks again whether a member that a row is to call can begin; none while no row waits for that.
    pub again: Option<Timestamp>,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTold {
    /// How each row of each open task stood at the last pass, by its id; none before the first.
    #[serde(default)]
    rows: Option<Marks>,
    /// The rows that waited, as a record without `rows` has them: every other row of it was offered before.
    #[serde(default, skip_serializing)]
    waiting: Option<Rows>,
    /// What rows waited for then and never comes.
    #[serde(default)]
    never: BTreeSet<Never>,
    /// The holds whose lead heard that all they name has ended.
    #[serde(default)]
    lapsed: BTreeSet<Lapsed>,
    /// The holds for nothing that `co` can see end, which the managers were asked about.
    #[serde(default)]
    stuck: BTreeSet<Stuck>,
    /// The rows that rest until the word on the owner's orders behind them is whole, by task, as their lead and their taker
    /// heard it.
    #[serde(default)]
    unworded: Unworded,
    /// The tasks without an open row whose lead heard so.
    #[serde(default)]
    bare: BTreeSet<String>,
    /// How many ends of its rows each task's lead heard of.
    #[serde(default)]
    ended: BTreeMap<String, usize>,
    /// The tasks the owner had paused.
    #[serde(default)]
    paused: BTreeSet<String>,
    /// The rows that called the one member whom they name and stand open since, each with the session that was called.
    #[serde(default)]
    called: ByRow,
    /// Since when each row stands open that called nobody yet, by the task and the row's id.
    #[serde(default)]
    uncalled: BTreeMap<String, BTreeMap<String, At>>,
    /// Since when each new large row stands open without a design of which its lead did not hear, by the task and the row's id.
    #[serde(default)]
    undesigned: BTreeMap<String, BTreeMap<String, At>>,
    /// The free rows whose offer reached nobody, as each who could take them was at work, by the task and the row's id.
    #[serde(default)]
    unoffered: BTreeMap<String, BTreeMap<String, Unoffered>>,
    /// Those whose take refuses that member, each with the reason that its lead heard.
    #[serde(default)]
    refused: ByRow,
}

/// A text for each of some rows, by the task and the row's id.
type ByRow = BTreeMap<String, BTreeMap<String, String>>;

/// A free row whose offer reached nobody.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Unoffered {
    /// Since when it stands open.
    since: At,
    /// Who had it when it came free, by name.
    #[serde(default)]
    had: Option<String>,
}

/// A row that waits for nothing and names one member alone.
struct Calls<'l> {
    task: &'l Task,
    row: &'l Row,
    member: &'l Member,
}

impl Calls<'_> {
    /// What `texts` has for its row.
    fn within<'t>(&self, texts: &'t ByRow) -> Option<&'t str> {
        let text = texts.get(&self.task.id)?.get(self.row.id())?;
        Some(text)
    }

    /// Whether `called` has its call to that member's session.
    fn is_in(&self, called: &ByRow) -> bool {
        self.within(called) == Some(self.member.session.as_str())
    }

    /// Writes `text` for its row into `texts`.
    fn note(&self, text: &str, texts: &mut ByRow) {
        let rows = texts.entry(self.task.id.clone()).or_default();
        rows.insert(self.row.id().to_owned(), text.to_owned());
    }
}

/// Rows of open tasks, by the task and their ids.
type Rows = BTreeMap<String, BTreeSet<String>>;

/// How the rows of each open task stand, by the task and the row's id.
type Marks = BTreeMap<String, BTreeMap<String, Mark>>;

/// The rows that rest until the word on the owner's orders behind them is whole, by task and id.
type Unworded = BTreeMap<String, BTreeMap<String, Rest>>;

/// How a row rested at a pass until the word on the owner's orders behind it is whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Rest {
    /// What it lacks, in words.
    why: String,
    /// The member who has it in work; none of a free one.
    taker: Option<String>,
}

/// How a row stood at a pass, as far as the next one tells of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mark {
    /// What it names has not come.
    Waits,
    /// Its state, its paused task or a second row of its name keeps everybody from it.
    Held,
    /// The member of this name took it.
    Taken(String),
    /// Whoever this owner cell names can begin it.
    Ready(String),
    /// It is free and has no points, so nobody is offered it.
    Unpointed,
    /// It is free and has no steps where they are asked for, so nobody is offered it.
    Stepless,
    /// It does not say which features it serves where that is asked, so nobody is offered it or called to it.
    Featureless,
}

impl ResolvedTold {
    /// How the rows stood at the last pass, where they stand as `now` says at this one.
    fn before(&self, now: &Marks) -> Option<Marks> {
        if self.rows.is_some() {
            return self.rows.clone();
        }
        let waiting = self.waiting.as_ref()?;
        let mut before = now.clone();
        for (task, ids) in waiting {
            let rows = before.entry(task.clone()).or_default();
            rows.extend(ids.iter().map(|id| (id.clone(), Mark::Waits)));
        }
        Some(before)
    }
}

/// A row waits for a name that never comes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Never {
    task: String,
    /// The name, as the row gives it.
    name: String,
    /// Why it never comes.
    stands: Stands,
    row: String,
}

/// A row that a person holds, with words that name only what has ended since.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Lapsed {
    task: String,
    row: String,
    /// Its state, with those words.
    state: String,
    /// How what they name ended, a line each.
    ended: Vec<String>,
}

/// A row that a person holds, with words that name nothing whose end `co` can see.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Stuck {
    task: String,
    row: String,
    /// Its state, with those words.
    state: String,
}

/// Why a pass told nothing.
#[derive(Debug, Error)]
pub enum ResolvedError {
    /// The tasks or a plan did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The orders of the work did not read.
    #[error(transparent)]
    Order(#[from] OrderError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The return of a parked ask did not log.
    #[error(transparent)]
    Log(#[from] MailroomError),
    /// Nobody could tell how the questions of the open tasks stand.
    #[error("the questions of the open tasks did not read: {0}")]
    Questions(Refusal),
    /// The kept task index or who takes a free row did not read.
    #[error(transparent)]
    Offers(#[from] Refusal),
}

/// What came of the rows that stand otherwise than before.
struct Turned {
    /// Who hears of them.
    tells: Vec<Tell>,
    /// The free ones, each by its task and its id, whose offer reached nobody, as each who could take it was at work, with who had
    /// it.
    unheard: Vec<(String, String, Option<String>)>,
}

/// The open tasks and their plans as one pass reads them.
struct Look {
    tasks: Vec<Arc<Task>>,
    /// The orders their work is offered in.
    orders: Orders,
    roster: Arc<Roster>,
    /// Who runs no task.
    gone: Absent,
    waits: Waits,
    /// The open tasks' questions, with their answers.
    questions: TaskQuestions,
    /// What asks are parked until, and how it stands.
    parked: Vec<Needed>,
    /// The rows with steps; none where a row is offered without them too.
    listed: Option<Listed>,
    /// Whether a row that does not say which features it serves is offered to nobody.
    asks_feature: bool,
    /// Which large rows wait for their design.
    limits: StaffLimits,
}

impl Look {
    fn of(
        store: &ReadStore,
        staff: &KeptStaff,
        set: &SettingsSet,
        room: &Room,
        offers: &impl Offering,
    ) -> Result<Look, ResolvedError> {
        let tasks = staff.read(|index, _| index.shared())?;
        let open: Vec<TaskId> = tasks
            .iter()
            .filter(|task| task.open())
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = room.of(&open).map_err(ResolvedError::Questions)?;
        let needs: Vec<Need> = room.read(|mailroom| mailroom.needs().cloned().collect());
        let word = OrderWords::read(
            set.config.routing.asks_word,
            &set.build,
            store,
            store.now(),
        )
        .map_err(Refusal::of)?;
        let waits = Waits::with(&tasks, |id| store.plan(id), &questions, &word, &needs)?;
        let roster = store.roster()?;
        Ok(Look {
            parked: needs.into_iter().map(|need| waits.alone(need)).collect(),
            orders: Orders::of(store)?,
            gone: roster.gone(&set.limits),
            roster,
            asks_feature: offers.asks_feature()?,
            limits: set.limits.clone(),
            listed: offers
                .asks_steps()
                .then(|| Listed::of(store, tasks.iter().map(|task| &**task))),
            tasks,
            waits,
            questions,
        })
    }

    fn open(&self) -> impl Iterator<Item = &Task> {
        self.tasks
            .iter()
            .map(|task| &**task)
            .filter(|task| task.open())
    }

    /// The unfinished rows of `task`.
    fn rows(&self, task: &Task) -> impl Iterator<Item = &Row> {
        self.waits.rows(&task.id).iter().filter(|row| row.open())
    }

    /// Which of the open rows come first.
    fn places(&self) -> Places {
        let open = self.open();
        self.orders
            .places(open.map(|task| (task, self.rows(task).cloned().collect())))
    }

    /// How each row stands. No row of a paused task can be begun. One that is being designed is left out, so that it comes
    /// free anew once its design leaves it one piece.
    fn marks(&self) -> Marks {
        let of = |task: &Task| {
            let (mut ids, mut twice) = (BTreeSet::new(), BTreeSet::new());
            for row in self.waits.rows(&task.id) {
                if !ids.insert(row.id()) {
                    twice.insert(row.id());
                }
            }
            let mark = |row: &Row| match twice.contains(row.id()) {
                true => Mark::Held,
                false => self.mark(task, row),
            };
            self.rows(task)
                .filter(|row| !self.in_design(task, row))
                .map(|row| (row.id().to_owned(), mark(row)))
                .collect()
        };
        self.open()
            .map(|task| (task.id.clone(), of(task)))
            .collect()
    }

    /// `row`, where its design comes first and is not done.
    fn large<'l>(&self, task: &'l Task, row: &'l Row) -> Option<LargeRow<'l>> {
        let large = || LargeRow::of(task, row);
        self.limits.designs_first_in(&task.id).then(large).flatten()
    }

    /// Whether the design of `row` is open, or merged and not yet split into its rows. Of a large row without one its lead
    /// hears how to open it, once it stood so for [`DESIGN_OPENS`].
    fn in_design(&self, task: &Task, row: &Row) -> bool {
        self.large(task, row).is_some() && task.has_design(row.id())
    }

    /// Takes the large rows out of `marks` that have no design, that `before` does not have and that stand so for less than
    /// [`DESIGN_OPENS`] at `now`; each with since when, which `known` has of those that an earlier pass took out.
    fn undesigned(
        &self,
        marks: &mut Marks,
        before: Option<&Marks>,
        known: &BTreeMap<String, BTreeMap<String, At>>,
        now: Timestamp,
    ) -> BTreeMap<String, BTreeMap<String, At>> {
        let mut waits: BTreeMap<String, BTreeMap<String, At>> = BTreeMap::new();
        let Some(before) = before else {
            return waits;
        };
        for task in self.open() {
            let Some(marks) = marks.get_mut(&task.id) else {
                continue;
            };
            for row in self
                .rows(task)
                .filter(|row| self.large(task, row).is_some())
            {
                let id = row.id();
                let stood = before
                    .get(&task.id)
                    .is_some_and(|rows| rows.contains_key(id));
                if stood || !matches!(marks.get(id), Some(Mark::Ready(_))) {
                    continue;
                }
                let since = known.get(&task.id).and_then(|rows| rows.get(id)).copied();
                let since = since.unwrap_or_else(|| At::from(now));
                if now.duration_since(since.into()) >= DESIGN_OPENS {
                    continue;
                }
                marks.remove(id);
                let rows = waits.entry(task.id.clone()).or_default();
                rows.insert(id.to_owned(), since);
            }
        }
        waits
    }

    /// Leaves each row that the owner's hold stops as `before` has it, so that its change is told once the hold ends.
    fn freeze(&self, marks: &mut Marks, before: Option<&Marks>) {
        let Some(hold) = &self.roster.hold else {
            return;
        };
        for task in self.open() {
            let Some(marks) = marks.get_mut(&task.id) else {
                continue;
            };
            let before = before.and_then(|before| before.get(&task.id));
            for row in self.rows(task).filter(|row| hold.stops(task, row)) {
                let was = before.and_then(|rows| rows.get(row.id()));
                match (marks.get_mut(row.id()), was) {
                    (Some(mark), Some(was)) => *mark = was.clone(),
                    _ => {
                        marks.remove(row.id());
                    }
                }
            }
        }
    }

    fn mark(&self, task: &Task, row: &Row) -> Mark {
        let needed = self.waits.needed(&task.id, row);
        let come = needed.iter().all(|one| one.stands == Stands::Done);
        if !come || task.paused.is_some() && !needed.is_empty() {
            return Mark::Waits;
        }
        if task.paused.is_some() {
            return Mark::Held;
        }
        match self.waits.state(&task.id, row) {
            RowState::Taken(by) | RowState::InReview { by, .. } => {
                Mark::Taken(by.to_owned())
            }
            RowState::Ready(Some(_))
                if row.free_for().is_some() && row.points.is_none() =>
            {
                Mark::Unpointed
            }
            RowState::Ready(Some(_))
                if row.free_for().is_some() && !self.has_steps(task, row) =>
            {
                Mark::Stepless
            }
            RowState::Ready(Some(_))
                if (row.free_for().is_some() || self.alone(row).is_some())
                    && self.asks_feature
                    && row.names_no_feature =>
            {
                Mark::Featureless
            }
            RowState::Ready(Some(cell)) => Mark::Ready(cell.to_string()),
            RowState::Ready(None)
            | RowState::Held(_)
            | RowState::Waits { .. }
            | RowState::Done
            | RowState::Dropped => Mark::Held,
        }
    }

    /// Whether `row` of `task` has steps, or needs none to be offered.
    fn has_steps(&self, task: &Task, row: &Row) -> bool {
        self.listed
            .as_ref()
            .is_none_or(|listed| listed.has(&task.id, row.id()))
    }

    /// The member of the staff whom `row` names alone and who begins it with a take; none where no message starts that member's
    /// program.
    fn alone(&self, row: &Row) -> Option<&Member> {
        let cell = row.cell()?;
        let mut members = self.roster.members().iter();
        members.find(|member| cell.begun_by(&member.name) && !member.is_started())
    }

    /// The members who heard of `row` of `task` by an offer or as a turn ended, `since` then, by session.
    fn hearers<'t>(
        task: &'t Task,
        row: &'t Row,
        since: At,
    ) -> impl Iterator<Item = &'t str> {
        let late = task.events.iter().rev();
        let late = late.take_while(move |event| event.at >= since);
        late.filter_map(|event| match &event.body {
            Body::PieceNamed(named) if named.why.is_none() && named.row == row.id() => {
                Some(named.member.as_str())
            }
            _ => None,
        })
    }

    /// The rows that `marks` has ready and that call a member.
    fn calls(&self, marks: &Marks) -> Vec<Calls<'_>> {
        let mut calls = Vec::new();
        for task in self.open() {
            for row in self.rows(task) {
                let mark = marks.get(&task.id).and_then(|rows| rows.get(row.id()));
                if let Some(Mark::Ready(_)) = mark
                    && let Some(member) = self.alone(row)
                {
                    calls.push(Calls { task, row, member });
                }
            }
        }
        calls
    }

    /// What rows wait for and never comes.
    fn never(&self) -> BTreeSet<Never> {
        let mut found = BTreeSet::new();
        for task in self.open() {
            for row in self.rows(task) {
                for one in self.waits.needed(&task.id, row) {
                    if one.stands.never() {
                        found.insert(Never {
                            task: task.id.clone(),
                            name: one.need.text,
                            stands: one.stands,
                            row: row.id().to_owned(),
                        });
                    }
                }
            }
        }
        found
    }

    /// The rows held for what has ended. A name that nobody can follow, as a request no task links, ends no hold.
    fn lapsed(&self) -> BTreeSet<Lapsed> {
        let mut found = BTreeSet::new();
        for task in self.open().filter(|task| task.paused.is_none()) {
            for row in self.rows(task) {
                let named = self.waits.held_for(row);
                let over =
                    |one: &Needed| !matches!(one.stands, Stands::Open | Stands::Unknown);
                if named.is_empty() || !named.iter().all(over) {
                    continue;
                }
                let line = |one: &Needed| match one.stands {
                    Stands::Dropped => {
                        format!("- `{}` was closed without a merge.", one.need.text)
                    }
                    _ => self.ended_so(task, &one.need),
                };
                found.insert(Lapsed {
                    task: task.id.clone(),
                    row: row.id().to_owned(),
                    state: row.state.clone().unwrap_or_default(),
                    ended: named.iter().map(line).collect(),
                });
            }
        }
        found
    }

    /// The rows held for nothing whose end `co` can see, so that nobody would hear when one may go on. Under the owner's
    /// hold or in a task the owner paused, none is until it goes on, but for those `told` before.
    fn stuck(&self, told: &BTreeSet<Stuck>) -> BTreeSet<Stuck> {
        let mut found = BTreeSet::new();
        for task in self.open() {
            for row in self.rows(task) {
                let Some(Wait::State(state)) = self
                    .waits
                    .wait(&task.id, row)
                    .filter(|wait| !wait.is_followed())
                else {
                    continue;
                };
                let hold = self.roster.hold.as_ref();
                let stopped = task.paused.is_some()
                    || hold.is_some_and(|hold| hold.stops(task, row));
                let one = Stuck {
                    task: task.id.clone(),
                    row: row.id().to_owned(),
                    state,
                };
                if !stopped || told.contains(&one) {
                    found.insert(one);
                }
            }
        }
        found
    }

    /// Each row that rests until the word on the owner's orders behind it is whole: a free one that waits for nothing else, and
    /// one in work whatever else it waits for. Those of a paused task stay as `told` has them, and are told once it goes on.
    fn unworded(&self, told: &Unworded) -> Unworded {
        let rests = |task: &Task| {
            if task.paused.is_some() {
                return told.get(&task.id).cloned().unwrap_or_default();
            }
            let rows = self.rows(task).filter_map(|row| {
                let wait = match row.taker() {
                    Some(_) => self.waits.lacks(&task.id, row),
                    None => self.waits.wait(&task.id, row),
                };
                let why = match wait? {
                    wait @ Wait::Word { .. } => wait.to_string(),
                    _ => return None,
                };
                let taker = row.taker().map(str::to_owned);
                Some((row.id().to_owned(), Rest { why, taker }))
            });
            rows.collect()
        };
        let rows = self.open().map(|task| (task.id.clone(), rests(task)));
        rows.filter(|(_, rows): &(_, BTreeMap<_, _>)| !rows.is_empty())
            .collect()
    }

    /// Tells of the rows that rest by `now` otherwise than by `told`: each lead what it has a word to give on, and whoever has
    /// a row in work that it rests, and that it goes on.
    fn rests(&self, now: &Unworded, told: &Unworded) -> Vec<Tell> {
        let mut tells = Vec::new();
        for task in self.open() {
            let (mut free, mut taken) = (String::new(), String::new());
            for row in self.rows(task) {
                let of = |rests: &'_ Unworded| {
                    rests
                        .get(&task.id)
                        .and_then(|rows| rows.get(row.id()))
                        .cloned()
                };
                let (is, was) = (of(now), of(told));
                if is == was {
                    continue;
                }
                tells.extend(self.taker_hears(task, row, is.as_ref(), was.as_ref()));
                let Some(Rest { why, taker }) = is else {
                    continue;
                };
                // Where the owner's answer or a second person's alone is missing, the lead gave their word already.
                let lacks = self.waits.lacks(&task.id, row);
                if lacks.is_some_and(|wait| wait.is_asked()) {
                    continue;
                }
                let list = if taker.is_some() {
                    &mut taken
                } else {
                    &mut free
                };
                list.push_str(&format!("\n- {} row `{}` {why}", task.id, row.id()));
            }
            for (begins, rows) in [
                (
                    "Nobody begins these rows before the word on the owner's order behind them is whole",
                    free,
                ),
                (
                    "These rows are in work and rest until the word on the owner's order behind them is whole",
                    taken,
                ),
            ] {
                if !rows.is_empty() {
                    let text = format!("{begins}:{rows}");
                    tells.push(Tell::act(self.lead(task), text, Wake::Now));
                }
            }
        }
        tells
    }

    /// Tells whoever has `row` of `task` in work that it rests, as `is` says, or that it goes on after it rested as `was` says.
    /// What a free one waits for no more is told with its offer.
    fn taker_hears(
        &self,
        task: &Task,
        row: &Row,
        is: Option<&Rest>,
        was: Option<&Rest>,
    ) -> Vec<Tell> {
        let name = format!("{} row `{}`", task.id, row.id());
        let had = was.and_then(|was| was.taker.as_deref());
        let text = match is {
            Some(Rest {
                why,
                taker: Some(_),
            }) => format!(
                "{name}, which you have in work, {why}.\nBuild nothing that hangs on it before. You hear when it goes on, and \
                 `co take` gives you another meanwhile."
            ),
            None if had.is_some() && had == row.taker() => {
                format!(
                    "{name} rests no more for the word on the owner's order: go on with it."
                )
            }
            _ => return Vec::new(),
        };
        self.to_owners(task, row, &text)
    }

    /// Asks the managers what each of `stuck` waits for.
    fn unstick<'l>(&self, stuck: impl Iterator<Item = &'l Stuck>) -> Option<Tell> {
        let rows: String = stuck
            .map(|one| format!("\n- {} `{}` is {}", one.task, one.row, one.state))
            .collect();
        let text = format!(
            "These rows are held for nothing whose end `co` can see, so nobody hears when one may go on. Name the row, \
             request, release, run or question that each waits for, or write `open` as its state.{rows}"
        );
        (!rows.is_empty()).then(|| Tell::act(MANAGER, text, Wake::Now))
    }

    /// The open tasks that have no unfinished row, so that nobody can begin work on them. Those the owner paused, and every one
    /// under the owner's hold, are none until they go on, but for those `told` before.
    fn bare(&self, told: &BTreeSet<String>) -> BTreeSet<String> {
        let held = |task: &Task| self.roster.hold.is_some() || task.paused.is_some();
        self.open()
            .filter(|task| !self.waits.rows(&task.id).iter().any(Row::open))
            .filter(|task| !held(task) || told.contains(&task.id))
            .map(|task| task.id.clone())
            .collect()
    }

    /// Tells the lead of each task of `bare` that was not `told` that nobody can begin work on it.
    fn unfilled(&self, bare: &BTreeSet<String>, told: &BTreeSet<String>) -> Vec<Tell> {
        let mut lists: BTreeMap<&str, String> = BTreeMap::new();
        for task in self
            .open()
            .filter(|task| bare.contains(&task.id) && !told.contains(&task.id))
        {
            *lists.entry(self.lead(task)).or_default() +=
                &format!("\n- {} {}", task.id, task.title);
        }
        let tell = |(lead, tasks)| {
            let text = format!(
                "These open tasks have no open subtask, so nobody can begin work on them. Give each its subtasks with \
                 `co plan`, or close it.{tasks}"
            );
            Tell::notice(lead, text, Wake::Now)
        };
        lists.into_iter().map(tell).collect()
    }

    /// Asks the lead of each of `lapsed` to let the row go on, or to say what holds it now.
    fn let_go<'l>(&self, lapsed: impl Iterator<Item = &'l Lapsed>) -> Vec<Tell> {
        let ask = |one: &Lapsed| {
            let task = self.open().find(|task| task.id == one.task)?;
            let text = format!(
                "{} row `{}` is held for what has ended: {}\n{}\nWrite `open` as its state, or what holds it now.",
                one.task,
                one.row,
                one.state,
                one.ended.join("\n")
            );
            Some(Tell::act(self.lead(task), text, Wake::Now))
        };
        lapsed.filter_map(ask).collect()
    }

    /// Who hears of `task`'s rows.
    fn lead<'t>(&self, task: &'t Task) -> &'t str {
        task.lead(&self.gone).unwrap_or(MANAGER)
    }

    /// Each end of a row that `task`'s log has, oldest first, with the member who ended it.
    fn ends(task: &Task) -> impl DoubleEndedIterator<Item = (&Finished, &str)> {
        task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(finished) => {
                Some((&**finished, task.member_id(&event.session)))
            }
            _ => None,
        })
    }

    /// The last end of the row that `need` of a row of `task` names.
    fn end(&self, task: &Task, need: &Need) -> Option<&Finished> {
        let (of, id) = need.row(&task.id)?;
        let task = self.tasks.iter().find(|one| one.id == of)?;
        Look::ends(task)
            .rev()
            .find(|(end, _)| end.row == id)
            .map(|(end, _)| end)
    }

    /// What `row` of `task` waited for, a line each with what it left.
    fn came(&self, task: &Task, row: &Row) -> String {
        let needed = self.waits.needed(&task.id, row);
        if needed.is_empty() {
            return "The plan names nothing more to wait for.\n".to_owned();
        }
        needed
            .iter()
            .map(|one| self.ended_so(task, &one.need) + "\n")
            .collect()
    }

    /// How `need` of a row of `task` ended, with what it left, as a line of a list.
    fn ended_so(&self, task: &Task, need: &Need) -> String {
        let how = match &need.what {
            What::Question { id, .. }
                if matches!(self.questions.answer(id), Some(Answer::TakenBack)) =>
            {
                "was taken back"
            }
            what => what.come(),
        };
        let left = match &need.what {
            What::Question { id, .. } => self
                .questions
                .answer(id)
                .and_then(Answer::words)
                .map(str::to_owned),
            _ => self.end(task, need).map(|end| end.results.join(", ")),
        };
        match left.filter(|left| !left.is_empty()) {
            Some(left) => format!("- `{}` {how}: {left}", need.text),
            None => format!("- `{}` {how}.", need.text),
        }
    }

    /// A notice to `task`'s lead.
    fn to_lead(&self, task: &Task, text: String) -> Vec<Tell> {
        vec![Tell::notice(self.lead(task), text, Wake::Now)]
    }

    /// A notice to each member of the staff who owns `row` of `task`.
    fn to_owners(&self, task: &Task, row: &Row, text: &str) -> Vec<Tell> {
        let owners = self
            .roster
            .members()
            .iter()
            .filter(|one| row.owned_by(&one.name));
        owners
            .map(|owner| {
                let of = task.id.parse().ok().map(|task| Subtask {
                    task,
                    row: row.id().to_owned(),
                });
                Tell::notice(To::piece(&owner.session, of), text, Wake::Now)
            })
            .collect()
    }

    /// Who hears that `row` of `task`, which is free for no role, waits no more.
    fn opened(&self, task: &Task, row: &Row) -> Vec<Tell> {
        let (id, name, came) = (&task.id, row.id(), self.came(task, row));
        if let Some(Wait::State(state)) = self.waits.wait(id, row) {
            let text = format!(
                "What {id} row `{name}` names has come, and its state still holds it: `{state}`. Open it, or leave it \
                 held.\n{came}"
            );
            return self.to_lead(task, text);
        }
        if let Some(wait @ Wait::Word { .. }) = self.waits.wait(id, row) {
            let text =
                format!("What {id} row `{name}` names has come, and it {wait}.\n{came}");
            return self.to_lead(task, text);
        }
        let text = format!(
            "{id} row `{name}` waits for nothing now: go on with it.\n{came}{}",
            Row::cut(&row.label)
        );
        match self.to_owners(task, row, &text) {
            tells if tells.is_empty() => {
                let text = format!(
                    "{id} row `{name}` waits for nothing now, and nobody of the staff owns it.\n{came}"
                );
                self.to_lead(task, text)
            }
            tells => tells,
        }
    }

    /// Who hears that `row` of `task`, which waits for nothing, names them: each of its owners but those that it named as `before`
    /// has it, who heard of it then.
    fn newly_named(&self, task: &Task, row: &Row, before: Option<&Mark>) -> Vec<Tell> {
        let text = format!(
            "{} row `{}` names you and waits for nothing: it is yours to begin.\n{}",
            task.id,
            row.id(),
            Row::cut(&row.label)
        );
        let mut owners = self.to_owners(task, row, &text);
        let Some(Mark::Ready(cell)) = before else {
            return owners;
        };
        owners.retain(|tell| {
            let owner = self.roster.by_session(&tell.address);
            !owner.is_some_and(|one| holds_name(cell, &one.name))
        });
        owners
    }

    /// The earliest moment at which a row opened that a pass `now` is the first to find open: a change brings its pass within
    /// that rest.
    fn opened_by(now: Timestamp) -> At {
        At::from(now - STORE_REST)
    }

    /// Whether `row` can be taken by a role and could not be as `before` has it.
    fn newly_free(row: &Row, mark: &Mark, before: Option<&Mark>) -> bool {
        matches!(mark, Mark::Ready(_)) && row.free_for().is_some() && before != Some(mark)
    }

    /// Who hears of the rows that stand otherwise than `before` says, the free ones offered by `offers`; what `told` has is of the
    /// pass before.
    fn turned(
        &self,
        marks: &Marks,
        before: &Marks,
        told: &ResolvedTold,
        offers: &impl Offering,
    ) -> Result<Turned, Refusal> {
        let mut unheard = Vec::new();
        let hold = self.roster.hold.as_ref();
        let (mut tells, mut free) = (Vec::new(), Vec::new());
        let mut unpointed: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut stepless: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut featureless: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for task in self.open() {
            let goes_on = task.paused.is_none() && told.paused.contains(&task.id);
            for row in self.rows(task) {
                let id = row.id();
                let Some(mark) = marks.get(&task.id).and_then(|rows| rows.get(id)) else {
                    continue;
                };
                if matches!(mark, Mark::Ready(_)) && self.alone(row).is_some() {
                    // Its call tells of it.
                    continue;
                }
                let was = before.get(&task.id).and_then(|rows| rows.get(id));
                let had = match was {
                    Some(Mark::Taken(by)) => Some(by.as_str()),
                    _ => None,
                };
                let waits = told.unoffered.get(&task.id).and_then(|rows| rows.get(id));
                let waits = waits.filter(|_| {
                    Look::newly_free(row, mark, None) && !Look::newly_free(row, mark, was)
                });
                if let Some(waits) = waits {
                    let held = hold.is_some_and(|hold| hold.stops(task, row));
                    let heard = Look::hearers(task, row, waits.since).next().is_some();
                    let stays = || (task.id.clone(), id.to_owned(), waits.had.clone());
                    unheard.extend(held.then(stays));
                    free.extend((!held && !heard).then(|| Vacancy {
                        task,
                        row,
                        had: waits.had.as_deref(),
                        heard: BTreeSet::new(),
                    }));
                    continue;
                }
                match (was, mark) {
                    _ if Look::newly_free(row, mark, was) => free.push(Vacancy {
                        task,
                        row,
                        had,
                        heard: BTreeSet::new(),
                    }),
                    (was, Mark::Unpointed) if was != Some(&Mark::Unpointed) => {
                        let rows = unpointed.entry(self.lead(task)).or_default();
                        rows.push(format!("- {} `{id}`", task.id));
                    }
                    (was, Mark::Stepless) if was != Some(&Mark::Stepless) => {
                        let rows = stepless.entry(self.lead(task)).or_default();
                        rows.push(format!(
                            "- `co plan steps {}/{id} --body-file -`",
                            task.id
                        ));
                    }
                    (was, Mark::Featureless) if was != Some(&Mark::Featureless) => {
                        let rows = featureless.entry(self.lead(task)).or_default();
                        rows.push(format!("- {} `{id}`", task.id));
                    }
                    (Some(Mark::Waits), Mark::Held | Mark::Taken(_) | Mark::Ready(_)) => {
                        tells.extend(self.opened(task, row));
                    }
                    (Some(Mark::Held), Mark::Ready(_))
                        if row.free_for().is_none() && goes_on =>
                    {
                        let text = format!(
                            "{} goes on, and its row `{id}` is yours to begin.\n{}",
                            task.id,
                            Row::cut(&row.label)
                        );
                        // Each member of the task hears that it goes on from the owner's word itself.
                        let mut owners = self.to_owners(task, row, &text);
                        owners.retain(|tell| !task.members.contains_key(&tell.address));
                        tells.extend(owners);
                    }
                    (Some(Mark::Taken(by)), Mark::Ready(_))
                        if row.free_for().is_none() =>
                    {
                        let text = format!(
                            "{} row `{id}` was let go by {by}: it is yours to begin.\n{}",
                            task.id,
                            Row::cut(&row.label)
                        );
                        tells.extend(self.to_owners(task, row, &text));
                    }
                    (
                        None
                        | Some(
                            Mark::Held
                            | Mark::Ready(_)
                            | Mark::Unpointed
                            | Mark::Stepless
                            | Mark::Featureless,
                        ),
                        Mark::Ready(_),
                    ) if row.free_for().is_none() => {
                        tells.extend(self.newly_named(task, row, was));
                    }
                    _ => {}
                }
            }
        }
        for (lead, rows) in unpointed {
            let text = format!(
                "These free rows have no points, and nobody is offered one before it has: write them with `co plan`, on \
                 the scale {}.\n{}",
                Points::SCALE.map(|number| number.to_string()).join(", "),
                rows.join("\n")
            );
            tells.push(Tell::act(lead, text, Wake::Now));
        }
        for (lead, rows) in stepless {
            let text = format!(
                "These free rows have no steps, and nobody is offered one before it has: write how each is built, a line \
                 a step, the last its merge.\n{}",
                rows.join("\n")
            );
            tells.push(Tell::act(lead, text, Wake::Now));
        }
        for (lead, rows) in featureless {
            let text = format!(
                "These rows do not say which feature they serve, and nobody is offered one or called to it before it does: \
                 write it into the cell `feature` with `co plan`, or `none` where the row builds nothing of the owner's.\n{}",
                rows.join("\n")
            );
            tells.push(Tell::act(lead, text, Wake::Now));
        }
        if free.is_empty() {
            return Ok(Turned { tells, unheard });
        }
        // The first offer is the one that a member at rest reads first.
        let places = self.places();
        free.sort_by_cached_key(|one: &Vacancy<'_>| places.of(&one.task.id, one.row));
        for (one, offer) in free.iter().zip(offers.offers(&free)?) {
            let (task, id) = (one.task, one.row.id());
            match offer {
                Offer::Told(heard) => tells.extend(heard),
                Offer::Later | Offer::Exhausted => {
                    let had = one.had.map(str::to_owned);
                    unheard.push((task.id.clone(), id.to_owned(), had));
                }
                Offer::Beside => {}
                Offer::Nobody(why) => {
                    let why = why.map(|why| format!("\n{why}")).unwrap_or_default();
                    let text = match self.large(task, one.row) {
                        Some(large) => {
                            format!("Nobody can take a free row yet: {large}.")
                        }
                        None => format!(
                            "{} row `{id}` is free, and no member can take it: send it to one.{why}",
                            task.id
                        ),
                    };
                    tells.extend(self.to_lead(task, text));
                }
            }
        }
        Ok(Turned { tells, unheard })
    }

    /// The question to a lead for each name of `never` that no row waited for in vain before.
    fn in_vain(&self, never: &BTreeSet<Never>) -> Vec<Tell> {
        let mut grouped: BTreeMap<(&str, &str, Stands), Vec<&str>> = BTreeMap::new();
        for one in never {
            let key = (one.task.as_str(), one.name.as_str(), one.stands);
            grouped.entry(key).or_default().push(&one.row);
        }
        let ask = |((id, name, stands), rows): ((&str, &str, Stands), Vec<&str>)| {
            let task = self.open().find(|task| task.id == id)?;
            let need = Need::of(name);
            let request = matches!(need.what, What::Request(_));
            let answer = match &need.what {
                What::Question { id, .. } => Some(
                    self.questions
                        .answer(id)
                        .and_then(Answer::words)
                        .unwrap_or(""),
                ),
                _ => None,
            };
            let why = match stands {
                Stands::Unknown if let What::Draft(repo) = &need.what => format!(
                    "is the page of a draft, which gets another address once it is published (`release:{repo}@<tag>` names it \
                     by the tag it will have)"
                ),
                Stands::Dropped if request => "was closed without a merge".to_owned(),
                Stands::Unknown if request => "is linked in no task, so nobody hears of its merge".to_owned(),
                Stands::Dropped if let Some(words) = answer => format!("was answered otherwise ({words})"),
                Stands::Unknown if answer.is_some() => "was asked in no open task".to_owned(),
                Stands::TakenBack => "was taken back by its asker".to_owned(),
                Stands::Unjudged => {
                    "was answered with no words kept to judge it by: read its answer, and take the name out where \
                     it is the one the row waits for"
                        .to_owned()
                }
                Stands::Left => "stands open in a closed task".to_owned(),
                Stands::Open | Stands::Done | Stands::Unknown => "is a row of no plan".to_owned(),
                Stands::Dropped => match self.end(task, &need).and_then(|end| end.dropped.as_deref()) {
                    Some(why) => format!("was given up ({why})"),
                    None => "was given up".to_owned(),
                },
            };
            let rows: Vec<String> = rows.iter().map(|row| format!("`{row}`")).collect();
            let text = format!(
                "{id}: `{name}` {why}, and {} waits for it still. Name what comes in its place, take the name out, or \
                 give the row up as well.",
                rows.join(", ")
            );
            Some(Tell::act(self.lead(task), text, Wake::Now))
        };
        grouped.into_iter().filter_map(ask).collect()
    }

    /// The ends of rows past the first `heard` of each task, for its lead, but for those the lead ended.
    fn ended(&self, heard: &BTreeMap<String, usize>) -> Vec<Tell> {
        let mut tells = Vec::new();
        for task in self.open() {
            let lead = self.lead(task);
            let from = heard.get(&task.id).copied().unwrap_or_default();
            for (end, by) in Look::ends(task).skip(from).filter(|(_, by)| *by != lead) {
                let by = task.name_of(by, &self.roster);
                let text = match &end.dropped {
                    Some(why) => format!(
                        "{} row `{}` was given up by {by}: {why}",
                        task.id, end.row
                    ),
                    None => {
                        let left: String = end
                            .results
                            .iter()
                            .map(|result| format!("\n- {result}"))
                            .collect();
                        format!(
                            "{} row `{}` is done, says {by}. It leaves:{left}",
                            task.id, end.row
                        )
                    }
                };
                tells.push(Tell::notice(lead, text, Wake::Ride));
            }
        }
        tells
    }

    /// What each lead hears at the first pass: which of its rows stand still though what they name has come, and which
    /// wait for what never comes.
    fn first(&self) -> Vec<Tell> {
        let mut lists: BTreeMap<&str, String> = BTreeMap::new();
        for task in self.open().filter(|task| task.paused.is_none()) {
            for row in self.rows(task) {
                let needed = self.waits.needed(&task.id, row);
                let named: Vec<String> = needed.iter().map(ToString::to_string).collect();
                let still = match needed.iter().any(|one| one.stands.never()) {
                    true => "never comes",
                    false if needed.is_empty() => continue,
                    false if needed.iter().any(|one| one.stands == Stands::Open) => {
                        continue
                    }
                    false => "has come",
                };
                *lists.entry(self.lead(task)).or_default() += &format!(
                    "- {} `{}`, {}: {} {still}\n",
                    task.id,
                    row.id(),
                    row.state.as_deref().unwrap_or("no state"),
                    named.join(", ")
                );
            }
        }
        let list = |(lead, rows)| {
            let text =
                format!("Unfinished rows whose wait is over, or never ends:\n{rows}");
            Tell::notice(lead, text, Wake::Now)
        };
        lists.into_iter().map(list).collect()
    }
}

impl<O: Offering> Resolved<O> {
    /// What is told of `rows`, each of which one member alone can begin, with `told` moved on past it: the first for each
    /// member that can begin now and did not hear of it, and to its lead each that the take refuses its member. Where a row
    /// calls nobody yet, the duty looks again after [`LOOK`]: a launcher, a turn, a review, a stage of work and the settings
    /// change without news. The end of a hold or of a rest is news. One that the end of a turn named to its member meanwhile calls
    /// nobody.
    fn call(
        &mut self,
        look: &Look,
        rows: Vec<Calls<'_>>,
        told: &mut ResolvedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        self.again = None;
        let called = mem::take(&mut told.called);
        let refused = mem::take(&mut told.refused);
        let uncalled = mem::take(&mut told.uncalled);
        let hold = look.roster.hold.as_ref();
        let mut tells = Vec::new();
        let mut waiting = Vec::new();
        for one in rows {
            if one.is_in(&called) {
                one.note(&one.member.session, &mut told.called);
                continue;
            }
            let id = one.row.id();
            let before = uncalled.get(&one.task.id).and_then(|rows| rows.get(id));
            let since = before.copied().unwrap_or_else(|| Look::opened_by(now));
            let mut hearers = Look::hearers(one.task, one.row, since);
            if hearers.any(|session| session == one.member.session) {
                one.note(&one.member.session, &mut told.called);
                continue;
            }
            let rows = told.uncalled.entry(one.task.id.clone()).or_default();
            rows.insert(id.to_owned(), since);
            let heard = one.within(&refused);
            if hold.is_some_and(|hold| hold.stops(one.task, one.row))
                || look.gone.runs_nothing(&one.member.session)
            {
                if look.gone.has(&one.member.session) {
                    self.again = Some(now + LOOK);
                }
                if let Some(heard) = heard {
                    one.note(heard, &mut told.refused);
                }
                continue;
            }
            let Some(why) = self.offers.refusal(one.task, one.row, one.member) else {
                waiting.push(one);
                continue;
            };
            self.again = Some(now + LOOK);
            one.note(why.reason(), &mut told.refused);
            if heard != Some(why.reason()) {
                let text = format!(
                    "{} row `{}` names {}, and its take would be refused, so nobody is called to it: {}",
                    one.task.id,
                    one.row.id(),
                    one.member.name,
                    why.reason()
                );
                tells.push(Tell::act(look.lead(one.task), text, Wake::Now));
            }
        }
        // Asked first: where nobody can begin, nothing more is read.
        let members: Vec<&Member> = waiting.iter().map(|one| one.member).collect();
        let startable = match members.is_empty() {
            true => BTreeSet::new(),
            false => self.offers.startable(&members)?,
        };
        let count = waiting.len();
        waiting.retain(|one| startable.contains(&one.member.session));
        if waiting.len() < count {
            self.again = Some(now + LOOK);
        }
        if waiting.is_empty() {
            return Ok(tells);
        }
        let places = look.places();
        waiting.sort_by_cached_key(|one| places.of(&one.task.id, one.row));
        let have = self
            .staff
            .assignments_of(&look.roster, &self.settings.now())?;
        let at_work = self.offers.at_work(&look.roster)?;
        let mut seen = BTreeSet::new();
        for one in waiting {
            let session = one.member.session.as_str();
            // What starts a turn and is not read yet is a piece on its way.
            let is_rung =
                |mailroom: &Mailroom| mailroom.inbox(session).unread().any(Sent::summons);
            if !seen.insert(session)
                || at_work.contains(session)
                || have.reads(session)
                || self.room.read(is_rung)
            {
                self.again = Some(now + LOOK);
                continue;
            }
            tells.push(self.summons(look, &one)?);
            one.note(session, &mut told.called);
            if let Some(rows) = told.uncalled.get_mut(&one.task.id) {
                rows.remove(one.row.id());
            }
        }
        Ok(tells)
    }

    /// The call of `one`, with the messages that wait at the row, which its member reads as its own from the take on.
    fn summons(&self, look: &Look, one: &Calls<'_>) -> Result<Tell, Refusal> {
        let Calls { task, row, member } = one;
        let at = Subtask {
            task: task.id.parse().map_err(Refusal::of)?,
            row: row.id().to_owned(),
        };
        let action = Action::work(CompanyRoles::position_of(&member.role), at.clone());
        let waiting: Vec<String> = self.room.read(|mailroom| {
            let all = mailroom.unrun().into_iter();
            let here = all.filter(|(on, _)| on.place() == action.place());
            here.map(|(_, sent)| format!("{} from {}", sent.id, sent.sender_name()))
                .collect()
        });
        let co = self.co.display();
        let mut text = format!(
            "{} row `{}` waits for nothing and is yours to begin: run `{co} take {} {}`.\n{}",
            task.id,
            row.id(),
            task.id,
            row.id(),
            Row::cut(&row.label)
        );
        if !look.waits.needed(&task.id, row).is_empty() {
            text +=
                &format!("\nWhat it waited for:\n{}", look.came(task, row).trim_end());
        }
        if !waiting.is_empty() {
            text += &format!(
                "\nAt the row wait {}: they are yours once you took it, and `{co} msg inbox` prints them then.",
                waiting.join(", ")
            );
        }
        let to = To::called(&member.session, action);
        let call = Tell::notice(to, text, Wake::Now).of(Matter::Row(at.clone()));
        Ok(Tell {
            names: vec![at],
            ..call
        })
    }
}

impl<O: Offering> Duty for Resolved<O> {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = NAME;
    const EVERY: Duration = PACE;
    type Told = ResolvedTold;
    type Error = ResolvedError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.again
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let news = PlanNews::of(&self.store, &self.staff, &self.room);
        Ok(Some(Box::new(news)))
    }

    fn posted(&mut self, tells: &[&Tell]) {
        self.offers.heard(tells);
    }

    fn pass(
        &mut self,
        told: &mut ResolvedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, ResolvedError> {
        let look = Look::of(
            &self.store,
            &self.staff,
            &self.settings.now(),
            &self.room,
            &self.offers,
        )?;
        self.room.meet(&look.parked, now.into())?;
        let (mut marks, never, lapsed) = (look.marks(), look.never(), look.lapsed());
        let before = told.before(&marks);
        let undesigned =
            look.undesigned(&mut marks, before.as_ref(), &told.undesigned, now);
        let called = self.call(&look, look.calls(&marks), told, now)?;
        look.freeze(&mut marks, before.as_ref());
        let mut tells = match before {
            None => look.first(),
            Some(before) => {
                let Turned { mut tells, unheard } =
                    look.turned(&marks, &before, told, &self.offers)?;
                let waited = mem::take(&mut told.unoffered);
                for (task, id, had) in unheard {
                    let since = waited.get(&task).and_then(|rows| rows.get(&id));
                    let since =
                        since.map_or_else(|| Look::opened_by(now), |waits| waits.since);
                    let rows = told.unoffered.entry(task).or_default();
                    rows.insert(id, Unoffered { since, had });
                    self.again = Some(now + LOOK);
                }
                tells.extend(
                    look.in_vain(&never.difference(&told.never).cloned().collect()),
                );
                tells.extend(look.ended(&told.ended));
                tells
            }
        };
        if !undesigned.is_empty() {
            self.again = Some(now + LOOK);
        }
        tells.extend(called);
        tells.extend(look.let_go(lapsed.difference(&told.lapsed)));
        let stuck = look.stuck(&told.stuck);
        tells.extend(look.unstick(stuck.difference(&told.stuck)));
        let unworded = look.unworded(&told.unworded);
        tells.extend(look.rests(&unworded, &told.unworded));
        let bare = look.bare(&told.bare);
        tells.extend(look.unfilled(&bare, &told.bare));
        let ends = look
            .open()
            .map(|task| (task.id.clone(), Look::ends(task).count()));
        let paused = look.open().filter(|task| task.paused.is_some());
        *told = ResolvedTold {
            rows: Some(marks),
            waiting: None,
            never,
            lapsed,
            stuck,
            unworded,
            bare,
            ended: ends.collect(),
            paused: paused.map(|task| task.id.clone()).collect(),
            called: mem::take(&mut told.called),
            refused: mem::take(&mut told.refused),
            uncalled: mem::take(&mut told.uncalled),
            undesigned,
            unoffered: mem::take(&mut told.unoffered),
        };
        Ok(tells)
    }
}

/// What a pass reads, as far as a change of it is news.
#[derive(PartialEq)]
struct Seen {
    /// Each open task's plan file, and whether the owner paused the task.
    plans: BTreeMap<String, (Option<FileStamp>, bool)>,
    /// How many pull requests the tasks link, how many of these are settled, how many merged, how many
    /// releases are out, how many runs are over, and how many requests someone outside the company opened.
    outside: [usize; 6],
    /// The designs that left a row one piece.
    whole: BTreeSet<PullRequestRef>,
    /// How the log of the owner's decisions stands, with the words on them.
    words: Option<FileStamp>,
    /// The owner's hold.
    hold: Option<Hold>,
    /// The members put to rest.
    resting: BTreeSet<String>,
}

/// How many changes of the store and ends of questions were counted, and what asks are parked until.
#[derive(Clone, PartialEq)]
struct Followed {
    parked: BTreeSet<String>,
    store: u64,
    questions: usize,
}

/// What wakes the duty: another text of an open task's plan, a task opened, closed, paused or let go on, a pull
/// request linked, settled or opened again, a design that left its row one piece, a release published, a run over, a request known to be from outside, a
/// question ended, a decision of the owner's or a word on one written, the owner's hold or a member's rest began or ended, or an ask parked until another thing than before.
pub(crate) struct PlanNews {
    store: Arc<ReadStore>,
    staff: Arc<KeptStaff>,
    room: Arc<Room>,
    /// How many changes the last look followed.
    moves: Option<Followed>,
    /// None before the first look, and after one that failed, which the pass tells of.
    seen: Option<Seen>,
}

impl PlanNews {
    /// That of the plans in `store`, whose tasks `staff` keeps and whose changes `room` counts.
    pub(crate) fn of(
        store: &Arc<ReadStore>,
        staff: &Arc<KeptStaff>,
        room: &Arc<Room>,
    ) -> PlanNews {
        PlanNews {
            store: Arc::clone(store),
            staff: Arc::clone(staff),
            room: Arc::clone(room),
            moves: None,
            seen: None,
        }
    }

    fn look(&self) -> Result<Seen, Refusal> {
        let stands = |task: &Arc<Task>| {
            let path = self
                .store
                .root()
                .join(&task.id)
                .join(TaskFile::Plan.to_string());
            let stamp =
                FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })?;
            Ok((task.id.clone(), (stamp, task.paused.is_some())))
        };
        let tasks = self.staff.read(|index, _| index.shared())?;
        let plans = tasks.iter().filter(|task| task.open()).map(stands);
        let settled = tasks.iter().flat_map(|task| task.settled.values());
        let merged = settled
            .clone()
            .filter(|settled| settled.body.state == PrState::Merged);
        let roster = self.store.roster().ok();
        Ok(Seen {
            plans: plans.collect::<Result<_, StoreError>>()?,
            outside: [
                tasks.iter().map(|task| task.prs.len()).sum(),
                settled.count(),
                merged.count(),
                tasks.iter().map(|task| task.published.len()).sum(),
                tasks.iter().map(|task| task.runs_over.len()).sum(),
                tasks.iter().map(|task| task.outside.len()).sum(),
            ],
            whole: tasks
                .iter()
                .flat_map(|task| task.left_whole.values())
                .map(|design| design.url.clone())
                .collect(),
            words: KeptLedger::stamp(&self.store)?,
            hold: roster.as_ref().and_then(|roster| roster.hold.clone()),
            resting: roster.map(|roster| roster.resting()).unwrap_or_default(),
        })
    }
}

impl News for PlanNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let seen = self.moves.clone();
            let moves = self.room.wait(Instant::now() + IDLE, |mailroom| {
                let moves = Followed {
                    parked: mailroom.needs().map(|need| need.text.clone()).collect(),
                    store: self.room.moves(Part::Store),
                    questions: mailroom.questions().ends(),
                };
                (seen.as_ref() != Some(&moves)).then_some(moves)
            });
            let Some(moves) = moves else {
                continue;
            };
            let ended = seen
                .as_ref()
                .is_some_and(|seen| seen.questions != moves.questions);
            let parked = seen.is_some_and(|seen| !moves.parked.is_subset(&seen.parked));
            self.moves = Some(moves);
            let look = self.look().ok();
            if ended || parked || look.is_none() || look != self.seen {
                self.seen = look;
                return Ok(());
            }
        }
    }
}
