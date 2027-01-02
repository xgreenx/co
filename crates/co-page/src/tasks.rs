//! `page.tasks`: the open tasks as they stand now.

mod blockers;
mod chain;
mod decisions;
pub(crate) mod lineup;
mod prs;

use std::{
    collections::{
        BTreeMap,
        HashSet,
    },
    sync::Arc,
};

use co_core::{
    At,
    Build,
    MemberName,
    Orbit,
    Refusal,
    Repo,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::{
    Projects,
    decisions::{
        KeptLedger,
        Moment,
    },
    times::Times,
};
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Screens,
};
use co_store::{
    Judged,
    Movers,
    Plan,
    Points,
    Row,
    RowState,
    board::TellsCarried,
    goal::Goal,
    order::{
        Base,
        Orders,
        Subtask,
    },
    raised::{
        TaskQuestions,
        TellsQuestions,
    },
    stamp::UtcDay as _,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Place,
        Step,
        Take,
        Task,
        TaskFile,
        Tasks as _,
    },
    unmarked,
};
use indexmap::IndexMap;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

pub use blockers::OpenBlocker;
pub use chain::Chain;
pub use decisions::Decided;
pub use prs::{
    Next,
    OpenPr,
};

use crate::{
    decisions::Places,
    features::{
        FeatureCounts,
        Specs,
        Told,
        Unread,
    },
    link::Sizes,
    plans::ids,
    reader::{
        Links as _,
        Reader,
    },
    stream::ReadsAhead,
    written::Written,
};

use self::lineup::Lineup;

/// `page.tasks`: the open tasks in the order of the company's list.
pub struct TasksRoute;

impl Route for TasksRoute {
    const NAME: &'static str = "page.tasks";
    type Ask = ();
    type Answer = Standing;
    const WRITES: bool = false;
}

/// The open tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// They, in the order of the board.
    pub tasks: Vec<OpenTask>,
    /// Which orders their places are of.
    #[serde(default)]
    pub bases: Bases,
    /// How many tasks are missing or lack a part, as a file of theirs or the log of the owner's decisions cannot be read.
    pub unread: usize,
    /// Those tasks, the missing ones first.
    pub unread_in: Vec<TaskId>,
}

/// How many times each order over all tasks was written: a new one names the one it was made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bases {
    /// The order of the tasks.
    pub board: Base,
    /// The rows set to a place of their own.
    pub global: Base,
}

/// An open task. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTask {
    /// Its id.
    pub id: TaskId,
    /// Its title.
    pub title: Option<Line>,
    /// The step it is at.
    pub step: Step,
    /// Its place on the board, counted from 1 over every open task, those the page leaves out too.
    #[serde(default)]
    pub place: Option<usize>,
    /// Whether it came after the board's order was written, and so stands behind all it names.
    #[serde(default)]
    pub new: bool,
    /// Which order of its rows their places are of.
    #[serde(default)]
    pub base: Base,
    /// Since when the owner has it paused; none while it goes on.
    pub paused: Option<At>,
    /// The open rows of its plan, in the plan's order.
    pub rows: Vec<OpenRow>,
    /// When its log last grew.
    pub last: At,
    /// What the table does not say of it.
    #[serde(flatten)]
    pub more: TaskMore,
    /// What is listed of it.
    #[serde(flatten)]
    pub lists: TaskLists,
}

/// What an open task is beyond its [`EpicFacts`](crate::table::EpicFacts). A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskMore {
    /// What it is for: the first sentence of its goal.
    pub goal: Option<Line>,
    /// How soon it is wanted; none for one without a place.
    pub orbit: Option<Orbit>,
    /// Since when it stands on its orbit.
    pub placed: Option<At>,
    /// Whether its pull requests merge without the owner.
    pub merges_without_owner: bool,
    /// How much of its plan is done; none for a plan without rows.
    pub filled: Option<Filled>,
    /// How much work its plan is, by the points of the rows that `filled` counts.
    /// None from a version that did not tell it.
    #[serde(default)]
    pub points: Option<Work>,
    /// What it waits for the longest; none where no row is open.
    #[serde(default)]
    pub chain: Option<Chain>,
    /// How many of its features are how far; none where it has none.
    #[serde(default)]
    pub spec: Option<Told<FeatureCounts>>,
    /// Its open blockers, in the order raised.
    pub blockers: Vec<OpenBlocker>,
}

/// The lists of an open task that grow with its age.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLists {
    /// Its open pull requests, in the order linked.
    pub prs: Vec<OpenPr>,
    /// The owner's decisions recorded in it or holding for it, less those that are over, the last said first.
    pub decisions: Vec<Decided>,
}

/// An open row of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRow {
    /// The first word of its label, with `~2` behind it for the second row of that word.
    pub id: Option<Line>,
    /// Its name, as its label gives it.
    pub label: Option<Line>,
    /// The standing members that own it.
    pub owners: Vec<MemberName>,
    /// The role it is free for.
    pub free_for: Option<Line>,
    /// How the orders name it, `T-0001/Menu`; none for a second open row of the same first word.
    #[serde(default)]
    pub key: Option<Subtask>,
    /// Its place in its task, counted from 1.
    #[serde(default)]
    pub place: Option<usize>,
    /// Whether it came after the order of its task was written.
    #[serde(default)]
    pub new: bool,
    /// Its place among the open rows of all tasks, counted from 1: work is offered in this order.
    #[serde(default)]
    pub global: Option<usize>,
    /// Whether it was set to that place, whatever the place of its task.
    #[serde(default)]
    pub set: bool,
    /// How much work it is; none where its plan says not.
    #[serde(default)]
    pub points: Option<Points>,
    /// What the table does not say of it.
    #[serde(flatten)]
    pub more: RowMore,
}

/// What an open row is beyond its [`RowFacts`](crate::table::RowFacts).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMore {
    /// The first sentence on it, where that is short.
    pub says: Option<Line>,
    /// Since when the member that took it holds it; none where the plan names its owner itself.
    pub taken: Option<At>,
    /// When its line in the plan was last written, a take of it included; none where the store cannot tell.
    pub written: Option<At>,
    /// What it waits for, where its state says so.
    pub on_hold: Option<Line>,
    /// Where it stands.
    #[serde(default)]
    pub state: Stand,
}

/// Where an open row stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stand {
    /// Whoever it is for may begin it.
    Open,
    /// A member took it and works on it.
    Taken,
    /// It cannot begin until something else has come.
    Waits,
    /// A person holds it.
    Held,
    /// The member who took it has a request of it open.
    InReview,
    /// Something this reader has no word for.
    #[default]
    #[serde(other)]
    Other,
}

impl From<RowState<'_>> for Stand {
    fn from(state: RowState<'_>) -> Stand {
        match state {
            RowState::Ready(_) => Stand::Open,
            RowState::Taken(_) => Stand::Taken,
            RowState::Waits { .. } => Stand::Waits,
            RowState::Held(_) => Stand::Held,
            RowState::InReview { .. } => Stand::InReview,
            RowState::Done | RowState::Dropped => Stand::Other,
        }
    }
}

/// How much work a plan is: the sums of its rows' points, and how many rows say none and so are in no sum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// The open rows' points.
    pub open: u32,
    /// The done ones'.
    pub done: u32,
    /// How many open rows say no points.
    pub open_without: usize,
    /// How many done ones say none.
    pub done_without: usize,
}

/// How many of a plan's rows are done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filled {
    /// The done ones.
    pub done: usize,
    /// Those and the open ones.
    pub all: usize,
}

/// The `page.tasks` route's handler.
pub struct OpenTasks {
    /// The store, for the tasks' plans and goals.
    pub store: Arc<ReadStore>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// The questions asked in the tasks.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The company's settings, for the repositories of a project.
    pub build: Build,
    /// When the lines of the plans were written.
    pub written: Arc<Written>,
    /// The decisions.
    pub ledger: Arc<KeptLedger>,
    /// How much the tasks' requests change.
    pub sizes: Arc<dyn Sizes>,
    /// Whose move each open request waits for.
    pub movers: Arc<dyn Movers>,
    /// Which verdicts of earlier commits count.
    pub carried: Box<TellsCarried>,
}

impl Serves for OpenTasks {
    type Route = TasksRoute;
    type Error = Refusal;

    /// The open tasks. One the list holds, or whose title names what it holds, is missing.
    fn serve(&self, (): ()) -> Result<Standing, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        // Without the projects no decision can be judged; the tasks still can.
        let projects = Projects::of(&self.build)
            .inspect_err(
                |error| tracing::warn!(%error, "co-page: the page shows no decision"),
            )
            .ok();
        // The questions have a lock of their own, so they are read before the staff is taken again.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self.questions.of(&ids)?;
        let orders = Orders::of(&*self.store).map_err(Refusal::of)?;
        let (mut open, missing, places, stand) = self.staff.read(|index, _| {
            (
                index.shared(),
                reader
                    .unread(index)
                    .filter_map(|id| id.parse().ok())
                    .collect(),
                projects.map(|projects| Places::of(index, projects)),
                index
                    .tasks()
                    .map(|task| (task.id.clone(), task.open()))
                    .collect::<Vec<_>>(),
            )
        })?;
        open.retain(|task| task.open());
        open.sort_by(|a, b| orders.by_task(a, b));
        // The files and whose move the requests wait for are read once the staff is free again.
        let carried = (self.carried)();
        let judged = Judged {
            movers: &*self.movers,
            carried: &*carried,
            now: self.store.now().into(),
        };
        let heads = open.iter().filter_map(|task| {
            Head::of(task, &questions, &reader, &judged, &*self.sizes)
        });
        let shown = heads.filter(|head| {
            !reader
                .screen
                .names([head.id.as_str(), &head.title], &head.repos)
        });
        let shown: Vec<Head> = shown.collect();
        self.written.begin(
            &self.store,
            &shown.iter().map(|head| &head.id).collect::<Vec<_>>(),
        );
        let ledger = self
            .ledger
            .read()
            .inspect_err(
                |error| tracing::warn!(%error, "co-page: the page shows no decision"),
            )
            .ok();
        let moment = Moment::at(&*self.store, self.store.now().utc_day()).knowing(stand);
        let standing = ledger
            .as_ref()
            .map(|read| read.ledger.standing_by_task(&moment))
            .zip(places);
        let tasks = self.staff.read(|index, _| index.shared())?;
        let specs = Specs::of(&self.store, shown.iter().map(|head| &head.id), &tasks)
            .inspect_err(|error| tracing::warn!(%error, "co-page: how far the features are is not known"))
            .ok();
        let lineup = Lineup::of(&self.store, orders, &tasks, &questions, &self.build)?;
        let times = Times::of(&self.build)
            .inspect_err(
                |error| tracing::warn!(%error, "co-page: the page shows no time of a chain"),
            )
            .ok()
            .flatten();
        let chains = Chain::each(&shown, &lineup, &reader, times.as_ref());
        let around = Around {
            specs: specs.as_ref(),
            lineup: &lineup,
            reader: &reader,
            chains: &chains,
        };
        let read = shown.into_iter().map(|head| {
            let decided = standing.as_ref().map(|(standing, places)| {
                let own = standing
                    .get(head.id.as_str())
                    .map_or(&[][..], Vec::as_slice);
                reader.decided(head.id.as_str(), own, places)
            });
            self.open_task(head, decided, &around)
        });
        let read: Vec<(OpenTask, bool)> = read.collect();
        let mut unread_in: Vec<TaskId> = missing;
        unread_in.extend(
            read.iter()
                .filter(|(_, whole)| !whole)
                .map(|(task, _)| task.id.clone()),
        );
        Ok(Standing {
            bases: Bases {
                board: lineup.orders.tasks.base,
                global: lineup.orders.set.base,
            },
            tasks: read.into_iter().map(|(task, _)| task).collect(),
            unread: unread_in.len(),
            unread_in,
        })
    }
}

impl ReadsAhead for OpenTasks {
    /// When the lines of each open task's plan were written, which git tells.
    fn read_ahead(&self) {
        let open = self.staff.read(|index, _| {
            let ids = index.open().filter_map(|task| task.id.parse().ok());
            ids.collect::<Vec<TaskId>>()
        });
        // Where the tasks do not read, the answer says so.
        let open = open.unwrap_or_default();
        self.written
            .begin(&self.store, &open.iter().collect::<Vec<_>>());
    }
}

impl OpenTasks {
    /// The task of `head` with what its files say and what was `decided` in it, and whether each of them could be read.
    fn open_task(
        &self,
        head: Head,
        decided: Option<Vec<Decided>>,
        around: &Around<'_>,
    ) -> (OpenTask, bool) {
        let Around {
            specs,
            lineup,
            reader,
            chains,
        } = *around;
        let unread = |error: &StoreError| tracing::warn!(task = %head.id, %error, "co-page: a file of the task is not read");
        let plan = self.store.plan(head.id.as_str()).inspect_err(unread).ok();
        let intake = self
            .store
            .text(head.id.as_str(), TaskFile::Intake)
            .inspect_err(unread)
            .ok();
        let whole = plan.is_some() && intake.is_some() && decided.is_some();
        let written = self.written.lines(&self.store, &head.id);
        let (rows, filled, points) =
            reader.rows(&head, &plan.unwrap_or_default(), &written, lineup);
        let spot = lineup.task(&head.id);
        let task = OpenTask {
            title: reader.line(&head.title, &head.repos),
            step: head.step,
            place: spot.map(|spot| spot.place),
            new: spot.is_some_and(|spot| spot.new),
            base: lineup.base(&head.id),
            paused: head.paused,
            rows,
            more: TaskMore {
                goal: intake
                    .as_deref()
                    .and_then(|intake| reader.goal(&head, intake)),
                orbit: head.place.map(|place| place.orbit),
                placed: head.place.map(|place| place.since),
                merges_without_owner: head.merges_without_owner,
                filled,
                points: Some(points),
                chain: chains.get(&head.id).copied(),
                spec: match specs {
                    Some(specs) => specs.counts(&head.id),
                    None => Some(Told::Unread(Unread::Unread)),
                },
                blockers: head.blockers,
            },
            lists: TaskLists {
                prs: head.prs,
                decisions: decided.unwrap_or_default(),
            },
            last: head.last,
            id: head.id,
        };
        (task, whole)
    }
}

/// What every open task is read with.
struct Around<'a> {
    /// None where the features cannot be read.
    specs: Option<&'a Specs>,
    lineup: &'a Lineup,
    reader: &'a Reader,
    /// The longest chain of each task with open rows.
    chains: &'a BTreeMap<TaskId, Chain>,
}

/// What a task's log says of it, its pull requests and blockers as the page shows them.
pub(crate) struct Head {
    id: TaskId,
    title: String,
    repos: Vec<Repo>,
    step: Step,
    place: Option<Place>,
    paused: Option<At>,
    merges_without_owner: bool,
    prs: Vec<OpenPr>,
    blockers: Vec<OpenBlocker>,
    /// The last take of each row of its plan.
    takes: IndexMap<String, Take>,
    last: At,
}

/// An open row of a plan.
struct Numbered<'r> {
    row: &'r Row,
    /// Its id on the page.
    id: &'r str,
    written: Option<At>,
    /// Its name in the orders; none for a second open row of the same first word.
    key: Option<Subtask>,
}

impl Head {
    fn of(
        task: &Task,
        questions: &TaskQuestions,
        reader: &Reader,
        judged: &Judged<'_>,
        sizes: &dyn Sizes,
    ) -> Option<Head> {
        let repos = task.repos();
        Some(Head {
            id: task.id.parse().ok()?,
            title: task.title.clone(),
            step: task.step(),
            place: task.place(),
            paused: task.paused.map(|pause| pause.since),
            merges_without_owner: task.merges_without_owner(),
            prs: reader.prs(task, &repos, judged, sizes),
            blockers: reader.blockers(task, questions, &repos),
            takes: task.row_takes.clone(),
            last: task.events.last()?.at,
            repos,
        })
    }
}

impl Reader {
    /// The first sentence of the goal `intake`, the `intake.md` of the task of `head`, gives; none where it gives none,
    /// or where any line of it names what the page never shows.
    fn goal(&self, head: &Head, intake: &str) -> Option<Line> {
        let goal = Goal::of(intake)?;
        if self
            .screen
            .names([head.id.as_str(), &goal.whole], &head.repos)
        {
            return None;
        }
        self.line(&goal.sentence, &head.repos)
    }

    /// The open rows of `plan`, the plan of the task of `head` with its lines `written`, each where it stands in
    /// `lineup`, how many of its rows are done, and how much work they are. A row that names what the page never shows is in none.
    fn rows(
        &self,
        head: &Head,
        plan: &Plan,
        written: &BTreeMap<String, Timestamp>,
        lineup: &Lineup,
    ) -> (Vec<OpenRow>, Option<Filled>, Work) {
        let mut open = Vec::new();
        let mut named = HashSet::new();
        let mut work = Work::default();
        let mut filled = Filled { done: 0, all: 0 };
        let rows = plan.rows();
        for (row, id) in rows.iter().zip(ids(&rows)) {
            let first = row.open() && !row.id().is_empty() && named.insert(row.id());
            let names = self
                .screen
                .names([head.id.as_str(), &row.line], &head.repos);
            if names {
                continue;
            }
            let points = row.points.map_or(0, |points| u32::from(u8::from(points)));
            let without = usize::from(row.points.is_none());
            match RowState::ended(row) {
                Some(RowState::Done) => {
                    filled.done += 1;
                    work.done += points;
                    work.done_without += without;
                }
                None if row.open() => {
                    work.open += points;
                    work.open_without += without;
                    open.push(self.row(
                        &Numbered {
                            row,
                            id: &id,
                            written: written.get(&row.line).map(|at| At::from(*at)),
                            key: first.then(|| Subtask {
                                task: head.id.clone(),
                                row: row.id().to_owned(),
                            }),
                        },
                        head,
                        lineup,
                    ));
                }
                _ => continue,
            }
            filled.all += 1;
        }
        (open, (filled.all > 0).then_some(filled), work)
    }

    fn row(&self, numbered: &Numbered<'_>, head: &Head, lineup: &Lineup) -> OpenRow {
        let Numbered {
            row,
            id,
            written,
            key,
        } = numbered;
        let id = self.line(id, &head.repos);
        // What the page may not name has no key either.
        let key = key.as_ref().filter(|_| id.is_some());
        let spot = key.and_then(|key| lineup.row(key));
        let repos = &head.repos;
        let label = self.label(row, repos);
        OpenRow {
            id,
            label: label
                .as_ref()
                .and_then(|label| self.line(&label.name, repos)),
            owners: self.owners(row),
            free_for: row.free_for().and_then(|role| self.line(role, repos)),
            place: spot.map(|spot| spot.place),
            new: spot.is_some_and(|spot| spot.new),
            global: key.and_then(|key| lineup.global(key)),
            set: key.is_some_and(|key| lineup.orders.set.holds(key)),
            points: row.points,
            more: RowMore {
                says: label.and_then(|label| self.line(&label.says?, repos)),
                taken: row.taken_in(&head.takes).map(|take| take.at),
                written: *written,
                on_hold: row
                    .on_hold()
                    .and_then(|state| self.line(&unmarked(state), repos)),
                state: lineup.now.stand(&head.id, row),
            },
            key: key.cloned(),
        }
    }
}
