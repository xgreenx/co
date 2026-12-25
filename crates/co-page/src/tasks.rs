//! `page.tasks`: the open tasks as they stand now.

mod blockers;
mod decisions;
mod prs;

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Build, MemberName, Orbit, Refusal, Repo, TaskId};
use co_ledger::Projects;
use co_ledger::decisions::{Ledger, Moment};
use co_messages::members::KeptStaff;
use co_shown::{Line, Screens};
use co_store::order::Orders;
use co_store::raised::{TaskQuestions, TellsQuestions};
use co_store::store::ReadStore;
use co_store::task::{Place, Step, Take, Task, TaskFile, Tasks as _};
use co_store::{Plan, Points, Row, RowState, unmarked};
use indexmap::IndexMap;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

pub use blockers::OpenBlocker;
pub use decisions::Decided;
pub use prs::{Next, OpenPr};

use crate::decisions::Places;
use crate::features::{FeatureCounts, Specs, Told, Unread};
use crate::plans::{RowsNow, ids};
use crate::reader::{Links as _, Reader};
use crate::written::Written;

/// What the goal's item in an `intake.md` starts with; the item runs over the lines after it to the next item or heading.
const GOAL: &str = "- **Goal**:";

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
    /// They, by orbit, those without a place last.
    pub tasks: Vec<OpenTask>,
    /// How many tasks are missing or lack a part, as a file of theirs or the log of the owner's decisions cannot be read.
    pub unread: usize,
    /// Those tasks, the missing ones first.
    pub unread_in: Vec<TaskId>,
}

/// An open task. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTask {
    /// Its id.
    pub id: TaskId,
    /// Its title.
    pub title: Option<Line>,
    /// What it is for: the first sentence of its goal.
    pub goal: Option<Line>,
    /// The step it is at.
    pub step: Step,
    /// How soon it is wanted; none for one without a place.
    pub orbit: Option<Orbit>,
    /// Since when it stands on its orbit.
    pub placed: Option<At>,
    /// Since when the owner has it paused; none while it goes on.
    pub paused: Option<At>,
    /// Whether its pull requests merge without the owner.
    pub merges_without_owner: bool,
    /// The open rows of its plan, in the plan's order.
    pub rows: Vec<OpenRow>,
    /// How much of its plan is done; none for a plan without rows.
    pub filled: Option<Filled>,
    /// How much work its plan is, by the points of the rows counted there.
    #[serde(default)]
    pub points: Work,
    /// How many of its features are how far; none where it has none.
    #[serde(default)]
    pub spec: Option<Told<FeatureCounts>>,
    /// Its open pull requests, in the order linked.
    pub prs: Vec<OpenPr>,
    /// The owner's decisions recorded in it or holding for it, less those that are over, the last said first.
    pub decisions: Vec<Decided>,
    /// Its open blockers, in the order raised.
    pub blockers: Vec<OpenBlocker>,
    /// When its log last grew.
    pub last: At,
}

/// An open row of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRow {
    /// The first word of its label, with `~2` behind it for the second row of that word.
    pub id: Option<Line>,
    /// Its name, as its label gives it.
    pub label: Option<Line>,
    /// The first sentence on it, where that is short.
    pub says: Option<Line>,
    /// The standing members that own it.
    pub owners: Vec<MemberName>,
    /// Since when the member that took it holds it; none where the plan names its owner itself.
    pub taken: Option<At>,
    /// When its line in the plan was last written, a take of it included; none where the store cannot tell.
    pub written: Option<At>,
    /// The role it is free for.
    pub free_for: Option<Line>,
    /// What it waits for, where its state says so.
    pub on_hold: Option<Line>,
    /// How much work it is; none where its plan says not.
    #[serde(default)]
    pub points: Option<Points>,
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
    pub written: Written,
}

impl Serves for OpenTasks {
    type Route = TasksRoute;
    type Error = Refusal;

    /// The open tasks. One the list holds, or whose title names what it holds, is missing.
    fn serve(&self, (): ()) -> Result<Standing, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        // Without the projects no decision can be judged; the tasks still can.
        let projects = Projects::of(&self.build)
            .inspect_err(|error| tracing::warn!(%error, "co-page: the page shows no decision"))
            .ok();
        // The questions have a lock of their own, so they are read before the staff is taken again.
        let ids = self.staff.read(|index, _| index.ids())?;
        let questions = self.questions.of(&ids)?;
        let orders = Orders::of(&*self.store).map_err(Refusal::of)?;
        let (heads, missing, places, stand) = self.staff.read(|index, _| {
            let mut open: Vec<&Task> = index.tasks().filter(|task| task.open()).collect();
            open.sort_by(|a, b| orders.by_task(a, b));
            let heads: Vec<Head> = open
                .into_iter()
                .filter_map(|task| Head::of(task, &questions, &reader))
                .collect();
            (
                heads,
                reader.unread(index).filter_map(|id| id.parse().ok()).collect(),
                projects.map(|projects| Places::of(index, projects)),
                index
                    .tasks()
                    .map(|task| (task.id.clone(), task.open()))
                    .collect::<Vec<_>>(),
            )
        })?;
        // The files are read once the staff is free again.
        let shown = heads
            .into_iter()
            .filter(|head| !reader.screen.names([head.id.as_str(), &head.title], &head.repos));
        let shown: Vec<Head> = shown.collect();
        self.written
            .begin(&self.store, &shown.iter().map(|head| &head.id).collect::<Vec<_>>());
        let ledger = Ledger::of(&*self.store)
            .inspect_err(|error| tracing::warn!(%error, "co-page: the page shows no decision"))
            .ok();
        let moment = Moment::at(&*self.store, self.store.now().to_zoned(TimeZone::UTC).date()).knowing(stand);
        let standing = ledger
            .as_ref()
            .map(|ledger| ledger.standing_by_task(&moment))
            .zip(places);
        let tasks = self.staff.read(|index, _| index.shared())?;
        let specs = Specs::of(&self.store, shown.iter().map(|head| &head.id), &tasks)
            .inspect_err(|error| tracing::warn!(%error, "co-page: how far the features are is not known"))
            .ok();
        let now = RowsNow::of(&self.store, &self.staff, &*self.questions)?;
        let read = shown.into_iter().map(|head| {
            let decided = standing.as_ref().map(|(standing, places)| {
                let own = standing.get(head.id.as_str()).map_or(&[][..], Vec::as_slice);
                reader.decided(own, places)
            });
            self.open_task(head, decided, specs.as_ref(), (&reader, &now))
        });
        let read: Vec<(OpenTask, bool)> = read.collect();
        let mut unread_in: Vec<TaskId> = missing;
        unread_in.extend(read.iter().filter(|(_, whole)| !whole).map(|(task, _)| task.id.clone()));
        Ok(Standing {
            tasks: read.into_iter().map(|(task, _)| task).collect(),
            unread: unread_in.len(),
            unread_in,
        })
    }
}

impl OpenTasks {
    /// The task of `head` with what its files say and what was `decided` in it, and whether each of them could be read.
    fn open_task(
        &self,
        head: Head,
        decided: Option<Vec<Decided>>,
        specs: Option<&Specs>,
        (reader, now): (&Reader, &RowsNow),
    ) -> (OpenTask, bool) {
        let text = |file| {
            let text = self.store.text(head.id.as_str(), file);
            text.inspect_err(|error| tracing::warn!(task = %head.id, %error, "co-page: a file of the task is not read"))
                .ok()
        };
        let (plan, intake) = (text(TaskFile::Plan), text(TaskFile::Intake));
        let whole = plan.is_some() && intake.is_some() && decided.is_some();
        let written = self.written.lines(&self.store, &head.id);
        let (rows, filled, points) = reader.rows(&head, &Plan::from(plan.unwrap_or_default().as_str()), &written, now);
        let task = OpenTask {
            title: reader.line(&head.title, &head.repos),
            goal: intake.as_deref().and_then(|intake| reader.goal(&head, intake)),
            step: head.step,
            orbit: head.place.map(|place| place.orbit),
            placed: head.place.map(|place| place.since),
            paused: head.paused,
            merges_without_owner: head.merges_without_owner,
            rows,
            filled,
            points,
            spec: match specs {
                Some(specs) => specs.counts(&head.id),
                None => Some(Told::Unread(Unread::Unread)),
            },
            decisions: decided.unwrap_or_default(),
            prs: head.prs,
            blockers: head.blockers,
            last: head.last,
            id: head.id,
        };
        (task, whole)
    }
}

/// What a task's log says of it, its pull requests and blockers as the page shows them.
struct Head {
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
    state: Stand,
}

impl Head {
    fn of(task: &Task, questions: &TaskQuestions, reader: &Reader) -> Option<Head> {
        let repos = task.repos();
        Some(Head {
            id: task.id.parse().ok()?,
            title: task.title.clone(),
            step: task.step(),
            place: task.place(),
            paused: task.paused.map(|pause| pause.since),
            merges_without_owner: task.merges_without_owner(),
            prs: reader.prs(task, &repos),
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
        let mut lines = intake.lines().skip_while(|line| !line.starts_with(GOAL));
        let first = lines.next()?.strip_prefix(GOAL)?;
        let rest = lines.take_while(|line| !line.starts_with("- ") && !line.starts_with('#'));
        let lines: Vec<&str> = [first].into_iter().chain(rest).map(str::trim).collect();
        let whole = lines.join(" ");
        if self.screen.names([head.id.as_str(), &whole], &head.repos) {
            return None;
        }
        let written = lines.iter().skip_while(|line| line.is_empty());
        let paragraph: Vec<&str> = written.take_while(|line| !line.is_empty()).copied().collect();
        let paragraph = paragraph.join(" ");
        let end = paragraph.find(". ").map_or(paragraph.len(), |at| at + 1);
        self.line(&unmarked(&paragraph[..end]), &head.repos)
    }

    /// The open rows of `plan`, the plan of the task of `head` with its lines `written`, each where it stands `now`, how
    /// many of its rows are done, and how much work they are. A row that names what the page never shows is in none.
    fn rows(
        &self,
        head: &Head,
        plan: &Plan,
        written: &BTreeMap<String, Timestamp>,
        now: &RowsNow,
    ) -> (Vec<OpenRow>, Option<Filled>, Work) {
        let mut open = Vec::new();
        let mut work = Work::default();
        let mut filled = Filled { done: 0, all: 0 };
        let rows = plan.rows();
        for (row, id) in rows.iter().zip(ids(&rows)) {
            let names = self.screen.names([head.id.as_str(), &row.line], &head.repos);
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
                            state: now.stand(&head.id, row),
                        },
                        head,
                    ));
                }
                _ => continue,
            }
            filled.all += 1;
        }
        (open, (filled.all > 0).then_some(filled), work)
    }

    fn row(&self, numbered: &Numbered<'_>, head: &Head) -> OpenRow {
        let Numbered {
            row,
            id,
            written,
            state,
        } = *numbered;
        let repos = &head.repos;
        let label = self.label(row, repos);
        OpenRow {
            id: self.line(id, repos),
            label: label.as_ref().and_then(|label| self.line(&label.name, repos)),
            says: label.and_then(|label| self.line(&label.says?, repos)),
            owners: self.owners(row),
            taken: row.taken_in(&head.takes).map(|take| take.at),
            written,
            free_for: row.free_for().and_then(|role| self.line(role, repos)),
            on_hold: row.on_hold().and_then(|state| self.line(&unmarked(state), repos)),
            points: row.points,
            state,
        }
    }
}
