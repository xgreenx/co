//! `page.tasks`: the open tasks as they stand now.

mod blockers;
mod decisions;
mod prs;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Line, MemberName, Orbit, Plan, Refusal, Repo, Row, Screens, TaskId};
use co_ledger::decisions::{Held, Ledger, Moment};
use co_messages::members::KeptStaff;
use co_store::store::Store;
use co_store::task::{Place, Step, Task, TaskFile, Tasks as _};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

pub use blockers::OpenBlocker;
pub use decisions::Decided;
pub use prs::{Next, OpenPr};

use crate::reader::{Reader, repos};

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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// They, by orbit, those nobody has placed last.
    pub tasks: Vec<OpenTask>,
    /// How many tasks are missing or lack a part, as a file of theirs or the log of the owner's decisions cannot be read.
    pub unread: usize,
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
    /// How soon it is wanted; none while nobody has placed it.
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
    /// Its open pull requests, in the order linked.
    pub prs: Vec<OpenPr>,
    /// The owner's decisions that hold for it or some of its rows, the last said first.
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
    /// Its label.
    pub label: Option<Line>,
    /// The standing members that own it.
    pub owners: Vec<MemberName>,
    /// The role it is free for.
    pub free_for: Option<Line>,
    /// What it waits for, where its state says so.
    pub on_hold: Option<Line>,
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
    pub store: Arc<Store>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for OpenTasks {
    type Route = TasksRoute;
    type Error = Refusal;

    /// The open tasks. One the list holds, or whose title names what it holds, is missing.
    fn serve(&self, (): ()) -> Result<Standing, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let (heads, unread) = self.staff.read(|index, _| {
            let mut open: Vec<&Task> = index.tasks().filter(|task| task.open()).collect();
            open.sort_by(|a, b| a.by_orbit(b));
            let heads: Vec<Head> = open.into_iter().filter_map(|task| Head::of(task, &reader)).collect();
            let broken = index.broken().keys();
            let unread = broken.filter(|id| !reader.screen.names([id.as_str()], &[]));
            (heads, unread.count())
        })?;
        // The files are read once the staff is free again.
        let shown = heads
            .into_iter()
            .filter(|head| !reader.screen.names([head.id.as_str(), &head.title], &head.repos));
        let ledger = Ledger::of(&*self.store)
            .inspect_err(|error| tracing::warn!(%error, "co-page: the page shows no decision"))
            .ok();
        let moment = Moment::at(&*self.store, self.store.now().to_zoned(TimeZone::UTC).date());
        let held = ledger.as_ref().map(|ledger| ledger.held_by_task(&moment));
        let read: Vec<(OpenTask, bool)> = shown.map(|head| self.open_task(head, held.as_ref(), &reader)).collect();
        let lacking = read.iter().filter(|(_, whole)| !whole).count();
        Ok(Standing {
            tasks: read.into_iter().map(|(task, _)| task).collect(),
            unread: unread + lacking,
        })
    }
}

/// The decisions that hold, by task; none when their log cannot be read.
type HeldByTask<'h, 'l> = Option<&'h BTreeMap<&'l TaskId, Vec<Held<'l>>>>;

impl OpenTasks {
    /// The task of `head` with what its files and the decisions in `held` say, and whether each of them could be read.
    fn open_task(&self, head: Head, held: HeldByTask<'_, '_>, reader: &Reader) -> (OpenTask, bool) {
        let text = |file| {
            let text = self.store.text(head.id.as_str(), file);
            text.inspect_err(|error| tracing::warn!(task = %head.id, %error, "co-page: a file of the task is not read"))
                .ok()
        };
        let (plan, intake) = (text(TaskFile::Plan), text(TaskFile::Intake));
        let whole = plan.is_some() && intake.is_some() && held.is_some();
        let (rows, filled) = reader.rows(&head, &Plan::from(plan.unwrap_or_default().as_str()));
        let held = held.and_then(|held| held.get(&head.id)).map_or(&[][..], Vec::as_slice);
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
            decisions: reader.decided(&head.id, held, &head.repos),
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
    last: At,
}

impl Head {
    fn of(task: &Task, reader: &Reader) -> Option<Head> {
        let repos = repos(task);
        Some(Head {
            id: task.id.parse().ok()?,
            title: task.title.clone(),
            step: task.step(),
            place: task.place(),
            paused: task.paused.map(|pause| pause.since),
            merges_without_owner: task.merges_without_owner(),
            prs: reader.prs(task, &repos),
            blockers: reader.blockers(task, &repos),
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
        self.line(&paragraph[..end], &head.repos)
    }

    /// The open rows of `plan`, the plan of the task of `head`, and how many of its rows are done. A row that names what
    /// the page never shows is in neither.
    fn rows(&self, head: &Head, plan: &Plan) -> (Vec<OpenRow>, Option<Filled>) {
        let mut met: HashMap<String, usize> = HashMap::new();
        let mut open = Vec::new();
        let mut filled = Filled { done: 0, all: 0 };
        for row in plan.rows() {
            // Counted before any is left out: a row keeps its id whatever the page shows of the others.
            let nth = met.entry(row.id().to_owned()).or_default();
            *nth += 1;
            let names = self.screen.names([head.id.as_str(), &row.line], &head.repos);
            if names || !(row.open() || row.done()) {
                continue;
            }
            filled.all += 1;
            if row.done() {
                filled.done += 1;
            } else {
                open.push(self.row(&row, *nth, &head.repos));
            }
        }
        (open, (filled.all > 0).then_some(filled))
    }

    /// `row`, the `nth` of its id in its plan.
    fn row(&self, row: &Row, nth: usize, repos: &[Repo]) -> OpenRow {
        let id = match nth {
            1 => row.id().to_owned(),
            _ => format!("{}~{nth}", row.id()),
        };
        let standing = self.directory.staff.iter();
        let names = standing.filter_map(|member| self.directory.names.get(member));
        OpenRow {
            id: self.line(&id, repos),
            label: self.line(&row.label, repos),
            owners: names
                .filter(|name| row.owned_by(name))
                .filter_map(|name| name.parse().ok())
                .collect(),
            free_for: row.free_for().and_then(|role| self.line(role, repos)),
            on_hold: row.on_hold().and_then(|state| self.line(state, repos)),
        }
    }
}
