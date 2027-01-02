//! `page.wishes`: what the owner wished for, and how far each wish is.

use std::sync::Arc;

use co_core::{
    Build,
    PullRequestRef,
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
    PageFile,
    Screens,
};
use co_store::{
    Plan,
    TableLine,
    raised::TellsQuestions,
    store::ReadStore,
    task::Tasks as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::PrLink,
    plans::{
        Named,
        Places,
        Plans,
        Progress,
        RowsNow,
        TaskRow,
        named,
        tasks,
    },
    reader::Reader,
};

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
    pub rows: Vec<TaskRow>,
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
    pub store: Arc<ReadStore>,
    /// The members and the tasks' repositories.
    pub staff: Arc<KeptStaff>,
    /// The questions a row may wait for.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
}

impl Serves for WishList {
    type Route = WishesRoute;
    type Error = Refusal;

    /// The wishes, none where `page.toml` names no list. One that names what the page never shows is missing.
    fn serve(&self, (): ()) -> Result<Wishes, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let Some(path) = PageFile::wishes(&self.build)? else {
            return Ok(Wishes {
                wishes: Vec::new(),
                unread: 0,
            });
        };
        let refused = |why: String| Refusal::new(format!("page.wishes: {path}: {why}"));
        let text = self.store.read(&path).map_err(|e| refused(e.to_string()))?;
        let text =
            text.ok_or_else(|| refused("no such file among the tasks".to_owned()))?;
        let list = Plan::from(String::from_utf8_lossy(&text).as_ref());
        let cells = list
            .lines()
            .filter_map(|line| line.cell(ROW).map(str::to_owned));
        let cells: Vec<String> = cells.collect();
        let places = self.staff.read(|index, _| Places::of(index))?;
        let plans = Plans::of(&self.store, cells.iter().flat_map(|cell| tasks(cell)));
        let sources = Sources {
            now: RowsNow::of(&self.store, &self.staff, &*self.questions, &self.build)?,
            plans,
            places,
        };
        let keeper = path.split('/').next().unwrap_or_default();
        let wishes = list.lines().filter_map(|line| {
            // A bare `#7` in a line is a pull request of the task that keeps the list or of one the line names.
            let named = tasks(line.cell(ROW).unwrap_or_default());
            let repos = named
                .flat_map(|task| sources.places.repos(task.as_str()))
                .chain(sources.places.repos(keeper));
            reader.wish(&line, &sources, &repos.collect::<Vec<_>>())
        });
        Ok(Wishes {
            wishes: wishes.collect(),
            unread: sources.plans.unread(),
        })
    }
}

/// What the rows that the wishes name are read from.
struct Sources {
    plans: Plans,
    places: Places,
    now: RowsNow,
}

impl Reader {
    /// The wish `line` of the list holds; none for a line that holds none, or names what the page never shows.
    fn wish(
        &self,
        line: &TableLine<'_>,
        sources: &Sources,
        repos: &[Repo],
    ) -> Option<Wish> {
        let Sources { plans, places, now } = sources;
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
            plans.get(task).map_or(&[][..], |plan| plan.rows.as_slice())
        });
        // A range names rows by their place alone, so each is judged by its own line too.
        let (mut rows, mut lost, mut unread) = (Vec::new(), Vec::new(), false);
        for Named { task, id, found } in names {
            let Some(plan) = plans.get(&task) else {
                unread = true;
                continue;
            };
            let row = show(&id);
            match plan.row(&id).filter(|_| found) {
                None => lost.extend(row.map(|row| LostRow { task, row })),
                Some(written)
                    if self.screen.names(
                        [task.as_str(), &written.line],
                        &places.repos(task.as_str()),
                    ) => {}
                Some(written) => {
                    let state = now.progress(&task, written);
                    rows.extend(row.map(|row| TaskRow { task, row, state }));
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
}

/// The state of a wish the list calls `written` and that `rows` make, and whether the two differ. A row begun makes a
/// planned wish one in work; none begun takes nothing back, since a plan doesn't say so of work that waits for its
/// merge. All rows done says nothing of whether the thing is live, so the written state stands and differs.
fn reckoned<'w>(written: &'w str, rows: &[TaskRow]) -> (&'w str, bool) {
    let states = rows.iter().map(|row| row.state);
    let mut counted = states
        .filter(|state| *state != Progress::Dropped)
        .peekable();
    if counted.peek().is_none() || ![PLANNED, IN_WORK].contains(&written) {
        return (written, false);
    }
    if counted.clone().all(|state| state == Progress::Done) {
        return (written, true);
    }
    match written == PLANNED && counted.any(|state| state != Progress::Waiting) {
        true => (IN_WORK, true),
        false => (written, false),
    }
}
