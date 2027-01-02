//! `page.rows`: every row of one task's plan, how far it is and what it comes after.

use crate::OneTask;
use std::sync::Arc;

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
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Passage,
    Screens,
};
use co_store::{
    Need,
    Points,
    Row,
    What,
    raised::TellsQuestions,
    store::ReadStore,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    features::{
        Specs,
        TaskFeature,
        Told,
        Unread,
    },
    plans::{
        Places,
        Planned,
        Plans,
        Progress,
        RowsNow,
        TaskRow,
        ids,
    },
    reader::Reader,
};

/// `page.rows`: the plan of a task, open or closed.
pub struct RowsRoute;

impl Route for RowsRoute {
    const NAME: &'static str = "page.rows";
    type Ask = OneTask;
    type Answer = Rows;
    const WRITES: bool = false;
}

/// The rows of a plan, in its order. One that names what the page never shows is missing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    /// They.
    pub rows: Vec<PlanRow>,
    /// The task's features with how far each is; none where it has none.
    #[serde(default)]
    pub spec: Option<Told<Vec<TaskFeature>>>,
}

/// A row of a plan. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRow {
    /// The first word of its label, with `~2` behind it for the second row of that word.
    pub id: Option<Line>,
    /// Its name, as its label gives it.
    pub label: Option<Line>,
    /// All of its label.
    pub text: Option<Passage>,
    /// The standing members that own it.
    pub owners: Vec<MemberName>,
    /// Since when the member that took it holds it; none where the plan names its owner itself.
    pub taken: Option<At>,
    /// How far it is.
    pub state: Progress,
    /// How much work it is; none where its plan says not.
    pub points: Option<Points>,
    /// The features it serves, by their names, `T-0002/Talk` for one of another task.
    #[serde(default)]
    pub features: Vec<Line>,
    /// The orbit it was placed on; none where it stands as the plan has it, and none once it is closed.
    pub orbit: Option<Orbit>,
    /// The ids of the rows of this plan that come first.
    pub after: Vec<Line>,
    /// The rows of other tasks that come first.
    pub elsewhere: Vec<TaskRow>,
    /// What it comes after, each as the plan's `after` cell names it, those that are no row among them.
    pub words: Vec<Line>,
}

/// The `page.rows` route's handler.
pub struct TaskPlan {
    /// The store, for the plans.
    pub store: Arc<ReadStore>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// The questions a row may wait for.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// The company's settings.
    pub build: Build,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for TaskPlan {
    type Route = RowsRoute;
    type Error = Refusal;

    /// The rows of the task's plan. A task the page never shows is refused in the words of one that does not exist.
    fn serve(&self, OneTask { task }: OneTask) -> Result<Rows, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let (title, places) = self.staff.read(|index, _| {
            let known = index.task(&task);
            (known.map(|known| known.title.clone()), Places::of(index))
        })?;
        reader.may_show(
            RowsRoute::NAME,
            &task,
            title.as_deref(),
            &places.repos(task.as_str()),
        )?;
        let own = Plans::of(&self.store, [task.clone()].into_iter());
        let plan = own.get(&task).ok_or_else(|| {
            Refusal::new(format!("page.rows: the plan of {task} cannot be read"))
        })?;
        let needs = plan.rows.iter().flat_map(|row| &row.needs);
        let plans = Plans::of(&self.store, needs.filter_map(Need::task).cloned());
        let log = self.staff.read(|index, _| {
            let known = index.task(&task);
            let of = |row| {
                let taken = known
                    .and_then(|known| known.take_of(row))
                    .map(|take| take.at);
                let place = known.and_then(|known| known.row_place(row));
                (taken, place.map(|place| place.orbit))
            };
            plan.rows.iter().map(of).collect()
        })?;
        let sources = Sources {
            task: &task,
            plan,
            log,
            plans: &plans,
            now: RowsNow::of(&self.store, &self.staff, &*self.questions, &self.build)?,
            places: &places,
        };
        let tasks = self.staff.read(|index, _| index.shared())?;
        let specs = Specs::of(&self.store, [&task].into_iter(), &tasks)
            .inspect_err(|error| tracing::warn!(%task, %error, "co-page: how far the features are is not known"));
        let repos = places.repos(task.as_str());
        Ok(Rows {
            rows: reader.plan_rows(&sources),
            spec: match specs {
                Ok(specs) => specs.list(&task, &repos, &reader),
                Err(_) => Some(Told::Unread(Unread::Unread)),
            },
        })
    }
}

/// What the rows of a plan are read from.
struct Sources<'s> {
    task: &'s TaskId,
    plan: &'s Planned,
    /// Since when the taker of each of its rows holds it, and the orbit the row was placed on, in their order.
    log: Vec<(Option<At>, Option<Orbit>)>,
    /// The plans of the tasks its rows wait for.
    plans: &'s Plans,
    now: RowsNow,
    places: &'s Places,
}

/// A row the page may show.
struct Shown<'s> {
    row: &'s Row,
    /// The id the page gives it.
    id: String,
    taken: Option<At>,
    orbit: Option<Orbit>,
    /// The repositories a bare `#7` in it may mean.
    repos: Vec<Repo>,
}

impl Reader {
    fn plan_rows(&self, sources: &Sources<'_>) -> Vec<PlanRow> {
        let shown = |((row, id), (taken, orbit)): ((_, String), &_)| {
            let repos = sources.repos(row);
            let names = self
                .screen
                .names([sources.task.as_str(), &row.line], &repos);
            (!names).then_some(Shown {
                row,
                id,
                taken: *taken,
                orbit: *orbit,
                repos,
            })
        };
        let rows = &sources.plan.rows;
        let log = &sources.log;
        let shown: Vec<Shown<'_>> = rows
            .iter()
            .zip(ids(rows))
            .zip(log)
            .filter_map(shown)
            .collect();
        let row = |Shown {
                       row,
                       id,
                       taken,
                       orbit,
                       repos,
                   }: &Shown<'_>| {
            let first = shown.iter().filter(|other| row.waits_for(other.row));
            let label = self.label(row, repos);
            PlanRow {
                id: self.line(id, repos),
                label: label
                    .as_ref()
                    .and_then(|label| self.line(&label.name, repos)),
                text: label.and_then(|label| {
                    Passage::of(&label.text, &[], &self.screen, repos).ok()
                }),
                owners: self.owners(row),
                taken: *taken,
                state: sources.now.progress(sources.task, row),
                points: row.points,
                features: row
                    .features
                    .iter()
                    .filter_map(|name| self.line(&name.to_string(), repos))
                    .collect(),
                orbit: *orbit,
                after: first
                    .filter_map(|first| self.line(&first.id, &first.repos))
                    .collect(),
                elsewhere: self.elsewhere(row, sources),
                words: row
                    .needs
                    .iter()
                    .filter_map(|need| self.line(&need.text, repos))
                    .collect(),
            }
        };
        shown.iter().map(row).collect()
    }

    /// The rows of other tasks that `row` comes after, less those the page never shows.
    fn elsewhere(&self, row: &Row, sources: &Sources<'_>) -> Vec<TaskRow> {
        let mut found: Vec<TaskRow> = Vec::new();
        for need in &row.needs {
            let What::Row {
                task: Some(task),
                id,
            } = &need.what
            else {
                continue;
            };
            let Some(plan) = sources.plans.get(task).filter(|_| task != sources.task)
            else {
                continue;
            };
            let repos = sources.places.repos(task.as_str());
            let written = plan.row(id);
            let shown = written
                .filter(|row| !self.screen.names([task.as_str(), &row.line], &repos));
            let first = shown.and_then(|written| {
                Some(TaskRow {
                    row: self.line(id, &repos)?,
                    state: sources.now.progress(task, written),
                    task: task.clone(),
                })
            });
            found.extend(first.filter(|first| !found.contains(first)));
        }
        found
    }
}

impl Sources<'_> {
    /// The repositories a bare `#7` in `row` may mean: those of its task and of each task it waits for.
    fn repos(&self, row: &Row) -> Vec<Repo> {
        let theirs = row
            .needs
            .iter()
            .filter_map(Need::task)
            .flat_map(|task| self.places.repos(task.as_str()));
        theirs
            .chain(self.places.repos(self.task.as_str()))
            .collect()
    }
}
