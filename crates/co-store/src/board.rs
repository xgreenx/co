//! The task store as one JSON document for the company board: each task's steps, members, PRs with whose turn it
//! is, the review groups each requires and the rounds each took, and its open blockers.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{
    At, Body, Group, Orbit, PrState, PullRequestRef, Refusal, Refuses, RouteName, StaffLimits, StoreJson, TaskId,
};
use co_github::LinkState;
use co_github::github::{ByPr, GitHub};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::order::{Base, OrderError, Orders};
use crate::raised::{RaisedId, Stands, TaskQuestions, TellsQuestions};
use crate::roster::{Roster, RosterError, Seating};
use crate::store::{ReadStore, StoreError};
use crate::task::{NoCarry, Round, Seat, Seated, Step, Stepped, Task, Tasks, Turn};

/// The version of the board's document.
const VERSION: u32 = 1;

/// `store.board`: `co task list` in either form; the company board reads it, so it names no caller.
pub struct BoardRoute;

impl Route for BoardRoute {
    const NAME: &'static str = "store.board";
    type Ask = Form;
    type Answer = Printed;
    const WRITES: bool = false;
}

/// Which form of `co task list` to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// The board's JSON document, [`Board`].
    Json,
    /// The table a member reads, [`Table`].
    Table,
}

/// `co task list` as it prints: the daemon answers the text, as the board reads its field order and spacing, and the
/// members its columns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Printed(pub String);

/// How many of the owner's decisions hold in each open task of a store that has one, which co-store cannot read itself.
pub type DecisionCounts = dyn Fn(&ReadStore) -> BTreeMap<String, usize> + Send + Sync;

/// The daemon's answer to [`BoardRoute`]: its store folded from every task's log at each ask, and for the table, each
/// open task's PR states from GitHub.
pub struct Boards {
    /// The store.
    pub store: Arc<ReadStore>,
    /// Where the table reads PR states.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// The log `co publish` writes, which the table names while commits wait.
    pub publish_log: PathBuf,
    /// What the standing members never take.
    pub limits: StaffLimits,
    /// The decisions' counts, read at each ask.
    pub decisions: Box<DecisionCounts>,
    /// The questions asked in the tasks.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
}

impl Boards {
    /// `co task list` in `form`.
    pub fn printed(&self, form: Form) -> Result<Printed, BoardError> {
        let decisions = (self.decisions)(&self.store);
        Ok(Printed(match form {
            Form::Json => Board::asked(&self.store, &self.limits, |tasks| self.questions.of(tasks))?
                .with_decisions(&decisions)
                .to_json()?,
            Form::Table => Table::of(&self.store, self.github.as_ref(), &self.publish_log, &decisions)?.to_string(),
        }))
    }
}

impl Serves for Boards {
    type Route = BoardRoute;
    type Error = BoardError;

    fn serve(&self, form: Form) -> Result<Printed, BoardError> {
        self.printed(form)
    }
}

/// An assigned session, its role and name, the repos it works in, and the Claude session ids that joined as it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Its session id.
    pub session: String,
    /// Its role on the task.
    pub role: String,
    /// Its name; empty for none.
    pub name: String,
    /// The repos it works in, joined by `, `; none when it works in every repo.
    pub repo: Option<String>,
    /// The Claude sessions that joined as it.
    pub claude: Vec<String>,
}

/// A linked PR: who linked it and when, whose turn it is, how each review group it requires stands, the heads
/// reviewers sent back, and the PR its merge waits on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pr {
    /// Its link.
    pub url: PullRequestRef,
    /// The member that linked it.
    pub author: String,
    /// When it was last linked.
    pub linked: At,
    /// Whose move it waits on.
    pub turn: Turn,
    /// Each review group it requires at its head.
    pub seats: Vec<ListedSeat>,
    /// Each head reviewers sent back.
    pub rounds: Vec<Round>,
}

/// A blocker no resolution answered yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenBlocker {
    /// Its id, `B1`.
    pub id: String,
    /// The asker's role.
    pub role: String,
    /// What blocks.
    pub what: String,
    /// Whom it goes to.
    pub to: String,
    /// When it was raised.
    pub at: At,
}

impl OpenBlocker {
    /// What holds the other moves of `task`, by its blockers and `questions`.
    fn all(task: &Task, questions: &TaskQuestions) -> Vec<OpenBlocker> {
        let role = |asker: &str| task.members.get(asker).cloned().unwrap_or_default();
        let open = questions.holding(task).into_iter().filter_map(|raised| {
            let Stands::Open { asker, what, .. } = raised.stands else {
                return None;
            };
            Some(OpenBlocker {
                role: match &raised.id {
                    RaisedId::Blocker(id) => task.blockers.get(id)?.body.role.clone(),
                    RaisedId::Question(_) => role(&asker),
                },
                id: raised.id.to_string(),
                what,
                to: raised.to,
                at: raised.since,
            })
        });
        open.collect()
    }
}

/// A task as the board shows it, and as `co task list --json` writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// Its id.
    pub id: String,
    /// Its title.
    pub title: String,
    /// The step it is at.
    pub step: Step,
    /// Its route's name, once triaged.
    pub route: Option<RouteName>,
    /// Each step it took.
    pub steps: Vec<ListedStep>,
    /// Its members, in the order assigned.
    pub members: Vec<Member>,
    /// Its linked PRs, in the order linked.
    pub prs: Vec<Pr>,
    /// Its open blockers.
    pub blockers: Vec<OpenBlocker>,
    /// How soon it is wanted; none for one without a place, or closed.
    pub orbit: Option<Orbit>,
    /// Since when it stands on its orbit.
    pub placed: Option<At>,
    /// How many of the owner's decisions hold in it, by [`Board::with_decisions`]; none on a closed one.
    #[serde(default)]
    pub decisions: usize,
}

impl Listed {
    /// `task` as the board shows it, its seats held by the standing members in `standing`.
    pub fn of(task: &Task, standing: &Seating) -> Listed {
        let place = task.place();
        let mut linked: IndexMap<&PullRequestRef, At> = IndexMap::new();
        for event in &task.events {
            if let Body::PrLinked(link) = &event.body {
                linked.insert(&link.url, event.at);
            }
        }
        let member = |(session, role): (&String, &String)| Member {
            session: session.clone(),
            role: role.clone(),
            name: task.names.get(session).cloned().unwrap_or_default(),
            repo: task.scopes.get(session).map(|repos| repos.join(", ")),
            claude: task
                .aliases
                .iter()
                .filter(|(_, member)| *member == session)
                .map(|(claude, _)| claude.clone())
                .collect(),
        };
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let prs = task
            .prs
            .iter()
            .filter_map(|(url, author)| {
                let (Ok(turn), Ok(seats)) = (turns.turn(url), turns.seats(url, standing));
                Some(Pr {
                    url: url.clone(),
                    author: author.clone(),
                    linked: *linked.get(url)?,
                    turn: turn?,
                    seats: seats.into_iter().map(ListedSeat::from).collect(),
                    rounds: task.rounds(url),
                })
            })
            .collect();
        Listed {
            id: task.id.clone(),
            title: task.title.clone(),
            step: task.step(),
            route: task.route.as_ref().map(|route| route.name),
            steps: task.steps.iter().map(ListedStep::from).collect(),
            members: task.members.iter().map(member).collect(),
            prs,
            blockers: OpenBlocker::all(task, &TaskQuestions::default()),
            orbit: place.map(|place| place.orbit),
            placed: place.map(|place| place.since),
            decisions: 0,
        }
    }
}

/// Every task that loads, the open ones by orbit and the closed ones last, and each task that does not load with why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    /// The tasks.
    pub tasks: Vec<Listed>,
    /// Each task whose log does not load, with why.
    pub unreadable: BTreeMap<String, String>,
}

/// Why the board could not be read.
#[derive(Debug, thiserror::Error)]
pub enum BoardError {
    /// The staff log reads as no roster.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The orders of the work do not read.
    #[error(transparent)]
    Order(#[from] OrderError),
    /// The store's git did not say what is unpublished.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The board does not write as JSON.
    #[error("the board writes as no JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Nobody told the questions of its tasks.
    #[error(transparent)]
    Questions(#[from] Refusal),
}

impl Refuses for BoardError {}

/// The store's tasks in the order `co task list` prints them: the open ones as [`Orders::by_task`] has them, then the
/// closed ones by id.
struct Lineup {
    /// Each task that loads.
    tasks: Vec<Arc<Task>>,
    /// Each task whose log does not load, with why.
    broken: BTreeMap<String, String>,
    /// Whether the manager wrote an order of the tasks.
    ordered: bool,
    /// The place of each open task in it, from 1.
    places: BTreeMap<String, usize>,
}

impl Lineup {
    /// The tasks of `store`, read without its lock.
    fn of(store: &ReadStore) -> Result<Lineup, BoardError> {
        let mut listing = store.tasks()?;
        let orders = Orders::of(store)?;
        listing.tasks.sort_by(|a, b| orders.by_task(a, b));
        let ordered = orders.tasks.base != Base::default();
        let open = listing.tasks.iter().filter(|task| ordered && task.open());
        Ok(Lineup {
            places: open.map(|task| task.id.clone()).zip(1..).collect(),
            ordered,
            tasks: listing.tasks,
            broken: listing.broken,
        })
    }
}

impl Board {
    /// The board of `store`, read without its lock; `limits` keep a standing member from the seats it never takes. Its
    /// open blockers are those of the tasks' own logs.
    pub fn of(store: &ReadStore, limits: &StaffLimits) -> Result<Board, BoardError> {
        Board::asked(store, limits, |_| Ok(TaskQuestions::default()))
    }

    /// The board as [`Board::of`] reads it, with the `questions` that hold a task's moves among its blockers.
    fn asked(
        store: &ReadStore,
        limits: &StaffLimits,
        questions: impl FnOnce(&[TaskId]) -> Result<TaskQuestions, Refusal>,
    ) -> Result<Board, BoardError> {
        let standing = Roster::of(store)?.seating(limits);
        let lineup = Lineup::of(store)?;
        let ids: Vec<TaskId> = lineup.tasks.iter().filter_map(|task| task.id.parse().ok()).collect();
        let questions = questions(&ids)?;
        let listed = lineup.tasks.iter().map(|task| Listed {
            blockers: OpenBlocker::all(task, &questions),
            ..Listed::of(task, &standing)
        });
        Ok(Board {
            tasks: listed.collect(),
            unreadable: lineup.broken,
        })
    }

    /// The board with how many decisions hold in each task `counts` names.
    pub fn with_decisions(mut self, counts: &BTreeMap<String, usize>) -> Board {
        for task in &mut self.tasks {
            task.decisions = counts.get(&task.id).copied().unwrap_or_default();
        }
        self
    }

    /// The board's document, one line of JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        StoreJson { ascii: false }.write(&Document {
            v: VERSION,
            tasks: &self.tasks,
            unreadable: &self.unreadable,
        })
    }
}

/// The board as its document carries it: the version first.
#[derive(Serialize)]
struct Document<'b> {
    v: u32,
    tasks: &'b [Listed],
    unreadable: &'b BTreeMap<String, String>,
}

/// What GitHub said of the PRs of some tasks.
#[derive(Default)]
pub(crate) struct Links(ByPr<LinkState>);

impl Links {
    /// The states of each PR of `tasks` that co's sync recorded no merge of, asked of `github` in one question; none
    /// with no answer.
    pub(crate) fn of<'t>(github: &dyn GitHub, tasks: impl IntoIterator<Item = &'t Task>) -> Links {
        let prs: Vec<PullRequestRef> = tasks
            .into_iter()
            .flat_map(|task| task.prs.keys().filter(|pr| !task.merged(pr)))
            .cloned()
            .collect();
        Links(github.links(&prs).unwrap_or_else(|error| {
            tracing::warn!(%error, "co-store: the table shows each PR by its turn, without GitHub's state");
            ByPr::default()
        }))
    }

    /// A line for each PR of `task`, and whether it is open: merged or closed, else whose move it waits on.
    pub(crate) fn lines(&self, task: &Task) -> Vec<(bool, String)> {
        let mut carry = NoCarry;
        let mut turns = task.turns(&mut carry);
        let line = |pr: &PullRequestRef| {
            let state = match task.merged(pr) {
                true => Some(PrState::Merged),
                false => self.0.get(pr).map(|link| link.state),
            };
            if let Some(state @ (PrState::Merged | PrState::Closed)) = state {
                return Some((false, format!("  {pr}  {state}\n")));
            }
            let Ok(turn) = turns.turn(pr);
            let turn = turn?;
            Some((true, format!("  {pr}  waiting on {} since {}\n", turn.who, turn.since)))
        };
        task.prs.keys().filter_map(line).collect()
    }

    /// The lines of `task`'s open PRs.
    pub(crate) fn open(&self, task: &Task) -> Vec<String> {
        self.lines(task)
            .into_iter()
            .filter_map(|(open, line)| open.then_some(line))
            .collect()
    }
}

/// `co task list`'s table: each task's place in the order of the tasks, or its orbit before the first order, then its id,
/// step and title, the open ones in that order, then the closed ones;
/// under an open task how many of the owner's decisions hold, with their page, and each PR merged or closed, else whose
/// move it waits on; each task whose log does not load; and the store's commits origin does not have yet, with the
/// log of the `co publish` that pushes them.
pub struct Table(String);

impl Table {
    /// The table of `store`: a PR co's sync recorded merged prints so, and each other PR of an open task has its state
    /// read from `github` in one question; with no answer, those PRs print their move. A line for unpublished commits
    /// names `publish_log`, and `decisions` counts those that hold in a task.
    pub fn of(
        store: &ReadStore,
        github: &dyn GitHub,
        publish_log: &Path,
        decisions: &BTreeMap<String, usize>,
    ) -> Result<Table, BoardError> {
        let lineup = Lineup::of(store)?;
        let open = lineup.tasks.iter().map(|task| &**task).filter(|task| task.open());
        let links = Links::of(github, open);
        let mut table = String::new();
        for task in &lineup.tasks {
            let place = match lineup.places.get(&task.id) {
                Some(place) => place.to_string(),
                None if lineup.ordered => "-".to_owned(),
                None => task
                    .place()
                    .map_or_else(|| "-".to_owned(), |place| place.orbit.to_string()),
            };
            let step = task.step().to_string();
            table += &format!("{place:<5}  {}  {step:<13}  {}\n", task.id, task.title);
            if !task.open() {
                continue;
            }
            if let Some(count) = decisions.get(&task.id) {
                table += &format!("  decisions that hold: {count}, .tasks/{}/decisions.md\n", task.id);
            }
            table.extend(links.lines(task).into_iter().map(|(_, line)| line));
        }
        for (task, error) in &lineup.broken {
            table += &format!("{task}  unreadable     {error}\n");
        }
        if let Some(waiting) = store.unpublished()? {
            table += &format!(
                "{waiting} in {}; `co publish` logs why in {}\n",
                store.root().display(),
                publish_log.display()
            );
        }
        Ok(Table(table))
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A step a task took, as the board lists it: to which step, when, and its note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedStep {
    /// The step.
    pub step: Step,
    /// When.
    pub at: At,
    /// Its note.
    pub note: String,
}

impl From<&Stepped> for ListedStep {
    fn from(stepped: &Stepped) -> ListedStep {
        ListedStep {
            step: stepped.step,
            at: stepped.at,
            note: stepped.note.clone(),
        }
    }
}

/// A review group a PR requires at its latest head, as the board lists it: how it stands and who holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedSeat {
    /// Its roles: an approval of any one meets it.
    pub roles: Group,
    /// How it stands.
    pub state: Seated,
    /// Who holds it.
    pub holders: Vec<String>,
}

impl From<Seat> for ListedSeat {
    fn from(seat: Seat) -> ListedSeat {
        ListedSeat {
            roles: seat.group,
            state: seat.state,
            holders: seat.holders,
        }
    }
}
