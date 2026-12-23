//! `page.wishes`: what the owner wished for, and how far each wish is.

mod named;

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{Build, Line, Plan, PullRequestRef, Refusal, Repo, Row, Screens, TableLine, TaskId};
use co_messages::members::KeptStaff;
use co_store::store::Store;
use co_store::task::{TaskFile, Tasks as _};
use serde::{Deserialize, Serialize};

use crate::link::PrLink;
use crate::reader::{Reader, repos};
use named::{Named, named, tasks};

/// `page.wishes`: the list `page.toml` names, in its order.
pub struct WishesRoute;

impl Route for WishesRoute {
    const NAME: &'static str = "page.wishes";
    type Ask = ();
    type Answer = Wishes;
    const WRITES: bool = false;
}

/// The owner's wishes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wishes {
    /// They.
    pub wishes: Vec<Wish>,
    /// How many plans a wish names cannot be read; such a wish keeps its written state.
    pub unread: usize,
}

/// A wish. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    /// Its number in its table.
    pub number: Option<u32>,
    /// Whether it is something the owner does on the page.
    pub kind: Kind,
    /// The heading its table stands under.
    pub section: Option<Line>,
    /// It, in the list's words.
    pub wish: Line,
    /// What an action does.
    pub what: Option<Line>,
    /// When the owner said it, as the list has it.
    pub said: Option<Line>,
    /// How far it is; planned where the list gives none.
    pub state: Line,
    /// The state the list gives, where the rows say otherwise.
    pub written: Option<Line>,
    /// The rows that make it, less those no plan has.
    pub rows: Vec<WishRow>,
    /// The rows the list names and no plan has.
    pub lost: Vec<LostRow>,
    /// The pull requests it links.
    pub prs: Vec<PrLink>,
}

/// What a wish is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Something the owner does on the page.
    Action,
    /// Anything else.
    Wish,
}

/// A row that makes a wish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WishRow {
    /// Its task.
    pub task: TaskId,
    /// Its id.
    pub row: Line,
    /// How far it is.
    pub state: RowState,
}

/// How far a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowState {
    /// Nobody works on it yet.
    Waiting,
    /// It is begun: a standing member holds it and it waits for no other row, or part of it is done.
    Held,
    /// It is done.
    Done,
    /// It was given up.
    Dropped,
}

/// A row no plan has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostRow {
    /// The task whose plan lacks it.
    pub task: TaskId,
    /// Its name in the list.
    pub row: Line,
}

/// The states rows tell apart, in the list's words. Any other stands as written: no row knows whether a thing is live,
/// or with the owner.
const PLANNED: &str = "planned";
const IN_WORK: &str = "in work";

/// The columns of the list, by their headings.
const NUMBER: &str = "#";
const ACTION: &str = "action";
const WISH: &str = "wish";
const WHAT: &str = "what happens";
const SAID: &str = "said";
const ROW: &str = "row";
const STATE: &str = "state";

/// The daemon's answer to `page.wishes`.
pub struct WishList {
    /// The build folder, whose `page.toml` names the list.
    pub build: Build,
    /// The tasks, the list's file and the plans.
    pub store: Arc<Store>,
    /// The members and the tasks' repositories.
    pub staff: Arc<KeptStaff>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
}

impl Serves for WishList {
    type Route = WishesRoute;
    type Error = Refusal;

    /// The wishes, none where `page.toml` names no list. One that names what the page never shows is missing.
    fn serve(&self, (): ()) -> Result<Wishes, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let Some(path) = self.build.wishes()? else {
            return Ok(Wishes {
                wishes: Vec::new(),
                unread: 0,
            });
        };
        let refused = |why: String| Refusal::new(format!("page.wishes: {path}: {why}"));
        let text = self.store.read(&path).map_err(|e| refused(e.to_string()))?;
        let text = text.ok_or_else(|| refused("no such file among the tasks".to_owned()))?;
        let list = Plan::from(String::from_utf8_lossy(&text).as_ref());
        let places = self
            .staff
            .read(|index, _| Places(index.tasks().map(|task| (task.id.clone(), repos(task))).collect()))?;
        let plans = self.plans(&list);
        let keeper = path.split('/').next().unwrap_or_default();
        let wishes = list.lines().filter_map(|line| {
            // A bare `#7` in a line is a pull request of the task that keeps the list or of one the line names.
            let named = tasks(line.cell(ROW).unwrap_or_default());
            let repos = named.flat_map(|task| places.of(task.as_str())).chain(places.of(keeper));
            reader.wish(&line, &plans, &places, &repos.collect::<Vec<_>>())
        });
        Ok(Wishes {
            wishes: wishes.collect(),
            unread: plans.values().filter(|plan| plan.is_none()).count(),
        })
    }
}

/// The plan of each task the list names; none where it cannot be read.
type Plans = BTreeMap<TaskId, Option<Planned>>;

/// The rows of a task's plan.
struct Planned {
    /// They.
    rows: Vec<Row>,
    /// The open ones among them.
    open: Vec<Row>,
}

/// The repositories of each task whose log reads.
struct Places(BTreeMap<String, Vec<Repo>>);

impl Places {
    /// Those a bare `#7` in a text of `task` may mean: any where its log does not say which.
    fn of(&self, task: &str) -> Vec<Repo> {
        let known = self.0.get(task).cloned();
        known.unwrap_or_else(|| self.0.values().flatten().cloned().collect())
    }
}

impl WishList {
    fn plans(&self, list: &Plan) -> Plans {
        let lines = list.lines();
        let cells = lines.filter_map(|line| line.cell(ROW).map(str::to_owned));
        let cells: Vec<String> = cells.collect();
        let mut plans = Plans::new();
        for task in cells.iter().flat_map(|cell| tasks(cell)) {
            plans.entry(task).or_insert_with_key(|task| {
                let text = self.store.text(task.as_str(), TaskFile::Plan);
                text.inspect_err(|error| tracing::warn!(%task, %error, "co-page: a wish's plan is not read"))
                    .ok()
                    .map(|text| {
                        let plan = Plan::from(text.as_str());
                        Planned {
                            rows: plan.rows(),
                            open: plan.open_rows(),
                        }
                    })
            });
        }
        plans
    }
}

impl Reader {
    /// The wish `line` of the list holds; none for a line that holds none, or names what the page never shows.
    fn wish(&self, line: &TableLine<'_>, plans: &Plans, places: &Places, repos: &[Repo]) -> Option<Wish> {
        let (kind, wish) = match (line.cell(ACTION), line.cell(WISH)) {
            (Some(action), _) => (Kind::Action, action),
            (None, Some(wish)) => (Kind::Wish, wish),
            (None, None) => return None,
        };
        let section = line.under().trim_start_matches('#').trim();
        if self.screen.names([line.text(), section], repos) {
            return None;
        }
        let show = |cell: &str| self.line(cell, repos);
        let cell = line.cell(ROW).unwrap_or_default();
        let names = named(cell, |task| {
            let plan = plans.get(task).and_then(Option::as_ref);
            plan.map_or(&[][..], |plan| plan.rows.as_slice())
        });
        // A range names rows by their place alone, so each is judged by its own line too.
        let (mut rows, mut lost, mut unread) = (Vec::new(), Vec::new(), false);
        for Named { task, id, found } in names {
            let Some(Some(plan)) = plans.get(&task) else {
                unread = true;
                continue;
            };
            let row = show(&id);
            let named = || plan.rows.iter().filter(|row| row.id() == id);
            // Of two rows with one id the open one is meant, as when a member takes it.
            match named()
                .find(|row| row.open())
                .or_else(|| named().next())
                .filter(|_| found)
            {
                None => lost.extend(row.map(|row| LostRow { task, row })),
                Some(written)
                    if self
                        .screen
                        .names([task.as_str(), &written.line], &places.of(task.as_str())) => {}
                Some(written) => {
                    let state = self.row_state(written, &plan.open);
                    rows.extend(row.map(|row| WishRow { task, row, state }));
                }
            }
        }
        let listed = line.cell(STATE).filter(|state| !state.is_empty());
        let written = listed.unwrap_or(PLANNED);
        let (state, differs) = if unread {
            (written, false)
        } else {
            reckoned(written, &rows)
        };
        Some(Wish {
            number: line.cell(NUMBER).and_then(|number| number.parse().ok()),
            kind,
            section: show(section),
            wish: show(wish)?,
            what: line.cell(WHAT).and_then(show),
            said: line.cell(SAID).and_then(show),
            state: show(state)?,
            written: listed.and_then(show).filter(|_| differs),
            rows,
            lost,
            prs: PullRequestRef::linked(cell).map(PrLink::from).collect(),
        })
    }

    /// How far `row` is, `open` the open rows of its plan.
    fn row_state(&self, row: &Row, open: &[Row]) -> RowState {
        if row.done() {
            return RowState::Done;
        }
        if row.closed() {
            return RowState::Dropped;
        }
        if row.half_done() {
            return RowState::Held;
        }
        let standing = self.directory.staff.iter();
        let mut names = standing.filter_map(|member| self.directory.names.get(member));
        let waits = row.on_hold().is_some() || !row.first_of(open).is_empty();
        match !waits && names.any(|name| row.owned_by(name)) {
            true => RowState::Held,
            false => RowState::Waiting,
        }
    }
}

/// The state of a wish the list calls `written` and that `rows` make, and whether the two differ. A row begun makes a
/// planned wish one in work; none begun takes nothing back, since a plan doesn't say so of work that waits for its
/// merge. All rows done says nothing of whether the thing is live, so the written state stands and differs.
fn reckoned<'w>(written: &'w str, rows: &[WishRow]) -> (&'w str, bool) {
    let states = rows.iter().map(|row| row.state);
    let mut counted = states.filter(|state| *state != RowState::Dropped).peekable();
    if counted.peek().is_none() || ![PLANNED, IN_WORK].contains(&written) {
        return (written, false);
    }
    if counted.clone().all(|state| state == RowState::Done) {
        return (written, true);
    }
    match written == PLANNED && counted.any(|state| state != RowState::Waiting) {
        true => (IN_WORK, true),
        false => (written, false),
    }
}
