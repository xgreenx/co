//! `stages.read`: how far each open row of the plans is, and what comes next for it. It is worked out at each ask, from
//! the store, from the checks that the daemon keeps of GitHub, and from the commit this program was built at.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::thread;

use co_core::company::PROGRAM_REPOSITORY;
use co_core::daemon::{Route, Serves};
use co_core::{
    At, Clock, Config, PrState, PullRequestRef, Refusal, ScopedAnswer, Sha, StaffLimits, TaskId, Whole as _,
};
use co_github::{ByPr, Carry, Checks, Ci, GitHub, GitHubError, KeptCarry};
use co_messages::members::KeptStaff;
use co_store::order::Subtask;
use co_store::raised::TellsQuestions;
use co_store::steps::{RowSteps, Steps};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{Task, TaskFile, Tasks as _};
use co_store::{Lacks, Next, Requested, Row, RowRequest, Stage, Stood, Waits};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::GitHubEvent;
use crate::headchecks::{HeadChecks, PERIOD};
use crate::hook::Kind;
use crate::hook::left::{Left, Reviewed, Said};
use crate::prs::Hears;

/// How many requests GitHub is asked about side by side.
const AT_ONCE: usize = 8;

/// `stages.read`: how far the open rows are.
pub struct StagesRoute;

impl Route for StagesRoute {
    const NAME: &'static str = "stages.read";
    type Ask = Ask;
    type Answer = Stages;
    const WRITES: bool = false;
}

/// Whose rows are asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The task; every open one without it.
    pub task: Option<TaskId>,
}

/// How far each open row is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stages {
    /// Each row; one whose requests nobody told of is left out.
    pub rows: BTreeMap<Subtask, Standing>,
    /// Why some are left out.
    pub failed: Option<String>,
}

/// Where a row stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// How far it is.
    pub stage: Stage,
    /// How many of its steps are done; none for a row without steps.
    pub steps: Option<StepsDone>,
    /// What comes next, and who does it.
    pub next: String,
    /// How many of its requests merged.
    pub merged: usize,
    /// Its requests that are open or merged, the open ones first.
    pub requests: Vec<PullRequestRef>,
    /// When something of it last changed in the tasks' logs.
    pub moved: Option<At>,
}

/// How many of a row's steps are done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepsDone {
    /// These are.
    pub done: usize,
    /// It has these.
    pub all: usize,
}

impl From<&Steps> for StepsDone {
    fn from(steps: &Steps) -> StepsDone {
        StepsDone {
            done: steps.done(),
            all: steps.all(),
        }
    }
}

impl Standing {
    fn of(stood: &Stood, requests: &[RowRequest], steps: Option<&Steps>) -> Standing {
        let mut requests: Vec<&RowRequest> = requests.iter().collect();
        requests.sort_by_key(|one| matches!(one.stands, Requested::Merged { .. }));
        Standing {
            stage: stood.next.stage(),
            steps: steps.map(StepsDone::from),
            next: stood.next.to_string(),
            merged: stood.merged,
            requests: requests.into_iter().map(|one| one.pr.clone()).collect(),
            moved: stood.moved,
        }
    }
}

impl fmt::Display for Standing {
    /// `in review, 3 of 5 steps done: approves by architect; 1 of 2 requests merged; last change 2026-12-24T09:30:00+00:00; <links>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.stage)?;
        if let Some(StepsDone { done, all }) = self.steps {
            write!(f, ", {done} of {all} steps done")?;
        }
        write!(f, ": {}", self.next)?;
        let all = self.requests.len();
        if self.merged > 0 && self.merged < all {
            write!(f, "; {} of {all} requests merged", self.merged)?;
        }
        if let Some(moved) = &self.moved {
            write!(f, "; last change {moved}")?;
        }
        if all > 0 {
            let links: Vec<String> = self.requests.iter().map(ToString::to_string).collect();
            write!(f, "; {}", links.join(" "))?;
        }
        Ok(())
    }
}

/// How many rows are at each stage, for an epic's own line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted(BTreeMap<Stage, usize>);

impl Stages {
    /// The rows of `task` by their stage.
    pub fn counted(&self, task: &TaskId) -> Counted {
        let mut counted = BTreeMap::new();
        for (_, row) in self.rows.iter().filter(|(key, _)| key.task == *task) {
            *counted.entry(row.stage).or_default() += 1;
        }
        Counted(counted)
    }
}

impl fmt::Display for Counted {
    /// The furthest first: `2 live, last look; 1 in review`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counted: Vec<String> = self
            .0
            .iter()
            .rev()
            .map(|(stage, rows)| format!("{rows} {stage}"))
            .collect();
        f.write_str(&counted.join("; "))
    }
}

/// The `stages.read` route's handler.
pub struct StageReads<G> {
    /// The tasks and the roster.
    pub staff: Arc<KeptStaff>,
    /// The plans.
    pub store: Arc<ReadStore>,
    /// The checks of the open requests, and the GitHub all is read from.
    pub checks: Arc<HeadChecks<G>>,
    /// The verdicts that count at a later head.
    pub carry: Arc<KeptCarry>,
    /// Which approves a request needs.
    pub config: Config,
    /// Who is off the staff.
    pub limits: Arc<StaffLimits>,
    /// The questions that rows wait for.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// The commit this program was built at; none for a development build, which passes for the newest.
    pub built: Option<String>,
    /// Whether this program holds the merge of each request asked about, which never changes while it runs.
    pub held: Mutex<HashMap<PullRequestRef, bool>>,
    /// What the approves of each open request lack, as last worked out.
    pub lacks: Mutex<HashMap<PullRequestRef, KeptLacks>>,
    /// Held over a read of GitHub, so that asks at once read it once.
    pub reading: Mutex<()>,
    /// The clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// What a request's approves lack, and what that was worked out from: it stands until one of these changes, an event names
/// the request or moves a branch of its repository, or it is [`PERIOD`] old.
pub struct KeptLacks {
    head: Sha,
    said: Said,
    at: Timestamp,
    lacks: Lacks,
}

impl KeptLacks {
    fn stands(&self, head: &Sha, said: &Said, now: Timestamp) -> bool {
        self.head == *head && self.said == *said && now.duration_since(self.at).unsigned_abs() < PERIOD
    }
}

impl<G: Send + Sync> Hears for StageReads<G> {
    fn hear(&self, event: &GitHubEvent) {
        let mut kept = self.lacks.lock().whole();
        kept.retain(|pr, _| {
            let moved = match event.kind {
                Kind::Push => true,
                Kind::PullRequest => event.number.is_none_or(|number| number == pr.number),
                _ => false,
            };
            pr.repo != event.repo || !moved
        });
    }
}

/// The requests of the rows asked for, as GitHub and the reviews tell them.
#[derive(Default)]
struct Told {
    stands: BTreeMap<PullRequestRef, Requested>,
    failed: Option<String>,
}

impl Told {
    fn fails(&mut self, error: &dyn fmt::Display) {
        tracing::warn!(%error, "co_watch::stages: some requests were not told");
        self.failed.get_or_insert_with(|| error.to_string());
    }
}

/// Whether the program holds the merge of a request, as GitHub answers it.
type Held = (PullRequestRef, Result<bool, GitHubError>);

/// The requests of `task` that are for its `row` and neither closed nor linked elsewhere since.
fn requests<'t>(task: &'t Task, row: &str) -> impl Iterator<Item = &'t PullRequestRef> {
    let of_row = task
        .pr_rows
        .iter()
        .filter(move |(_, rows)| rows.iter().any(|one| one == row));
    of_row.map(|(pr, _)| pr).filter(|pr| {
        let settled = task.settled.get(*pr).map(|settled| settled.body.state);
        settled != Some(PrState::Closed)
    })
}

/// When something of `row` last changed: its take, a link, a verdict or the end of a request.
fn moved(task: &Task, row: &Row, requests: &[&PullRequestRef]) -> Option<At> {
    let taken = task.row_takes.get(row.id()).map(|take| take.at);
    let of_requests = requests.iter().flat_map(|pr| {
        let thread = task.thread(&(*pr).into());
        let said = thread.last().map(|entry| entry.event.at);
        let settled = task.settled.get(*pr).map(|settled| settled.at);
        [said, settled, task.linked_at(pr)]
    });
    of_requests.flatten().chain(taken).max()
}

/// What `ask` answers for each of `items`, [`AT_ONCE`] of them side by side, in their order.
fn at_once<T: Send, A: Send>(items: Vec<T>, ask: impl Fn(T) -> A + Sync) -> Vec<A> {
    let mut answers = Vec::with_capacity(items.len());
    let mut items = items.into_iter();
    loop {
        let some: Vec<T> = items.by_ref().take(AT_ONCE).collect();
        if some.is_empty() {
            return answers;
        }
        thread::scope(|scope| {
            let asked: Vec<_> = some.into_iter().map(|item| scope.spawn(|| ask(item))).collect();
            answers.extend(asked.into_iter().map(ScopedAnswer::joined));
        });
    }
}

impl<G: GitHub + Send + Sync> StageReads<G> {
    /// How each open one of `prs` stands, by its checks and its approves.
    fn open(&self, prs: &[PullRequestRef], told: &mut Told) -> Result<(), Refusal> {
        if prs.is_empty() {
            return Ok(());
        }
        let checks: ByPr<Ci> = match self.checks.read(prs, self.clock.now()) {
            Ok(checks) => checks,
            Err(error) => {
                told.fails(&error);
                return Ok(());
            }
        };
        let reviewed: Vec<(&PullRequestRef, &Ci, Option<Reviewed>)> = self.staff.read(|index, roster| {
            let gone = roster.gone(&self.limits);
            let of = |(pr, ci)| {
                let reviewed = Reviewed::of(pr, "", (index, roster), gone.clone(), &self.config);
                (pr, ci, reviewed)
            };
            checks.iter().map(of).collect()
        })?;
        let github = self.checks.github();
        let now = self.clock.now();
        let mut open = Vec::new();
        let kept = self.lacks.lock().whole();
        for (pr, ci, reviewed) in reviewed {
            match reviewed {
                _ if ci.draft => drop(told.stands.insert(pr.clone(), Requested::Draft)),
                Some(reviewed) => {
                    let (checks, said) = (Checks::from(ci), reviewed.said());
                    let kept = kept.get(pr).filter(|kept| kept.stands(&ci.head, &said, now));
                    match kept.map(|kept| kept.lacks.clone()) {
                        Some(lacks) => drop(told.stands.insert(pr.clone(), Requested::Open { checks, lacks })),
                        None => open.push((pr, ci, reviewed, said)),
                    }
                }
                None => {}
            }
        }
        drop(kept);
        let lefts = at_once(open, |(pr, ci, reviewed, said)| {
            let ask = |carry: &mut Carry<'_>| reviewed.left(&ci.head, &self.config, &*github, carry);
            (pr, ci, said, self.carry.lend(ask))
        });
        for (pr, ci, said, left) in lefts {
            let lacks = match left {
                Ok(Left::Changes(_)) => Lacks::Changes,
                Ok(Left::Reviews(groups)) => Lacks::Approves(groups.unwrap_or_default()),
                Ok(Left::Line(_) | Left::Ready) => Lacks::Nothing,
                Err(error) => {
                    told.fails(&error);
                    continue;
                }
            };
            let kept = KeptLacks {
                head: ci.head.clone(),
                said,
                at: now,
                lacks: lacks.clone(),
            };
            self.lacks.lock().whole().insert(pr.clone(), kept);
            let checks = Checks::from(ci);
            told.stands.insert(pr.clone(), Requested::Open { checks, lacks });
        }
        Ok(())
    }

    /// Whether this program holds each merged one of `prs`: yes for one of another repository, which nothing builds in.
    fn merged(&self, prs: &[PullRequestRef], told: &mut Told) {
        let of_program = |pr: &&PullRequestRef| pr.repo.as_str() == PROGRAM_REPOSITORY;
        let (program, others): (Vec<_>, Vec<_>) = prs.iter().partition(|pr| of_program(pr));
        let serves = |pr: &PullRequestRef, serves| (pr.clone(), Requested::Merged { serves });
        told.stands.extend(others.into_iter().map(|pr| serves(pr, true)));
        let Some(built) = &self.built else {
            told.stands.extend(program.into_iter().map(|pr| serves(pr, true)));
            return;
        };
        let held = self.held.lock().whole().clone();
        let new: Vec<PullRequestRef> = program
            .iter()
            .filter(|pr| !held.contains_key(**pr))
            .map(|pr| (*pr).clone())
            .collect();
        let asked = self.holds(&new, built).unwrap_or_else(|error| {
            told.fails(&error);
            Vec::new()
        });
        let mut held = self.held.lock().whole();
        for (pr, holds) in asked {
            match holds {
                Ok(holds) => drop(held.insert(pr, holds)),
                Err(error) => told.fails(&error),
            }
        }
        for pr in program {
            if let Some(holds) = held.get(pr) {
                told.stands.extend([serves(pr, *holds)]);
            }
        }
    }

    /// Whether the commit `built` holds the merge of each of `prs`, asked of GitHub [`AT_ONCE`].
    fn holds(&self, prs: &[PullRequestRef], built: &str) -> Result<Vec<Held>, GitHubError> {
        if prs.is_empty() {
            return Ok(Vec::new());
        }
        let github = self.checks.github();
        let merges = github.settlements(prs)?;
        let merges: Vec<(PullRequestRef, Sha)> = merges
            .into_iter()
            .filter_map(|(pr, settlement)| Some((pr, settlement.commit?)))
            .collect();
        Ok(at_once(merges, |(pr, commit)| {
            let holds = github.contains(&pr.repo, &commit, built);
            (pr, holds)
        }))
    }
}

impl<G: GitHub + Send + Sync> Serves for StageReads<G> {
    type Route = StagesRoute;
    type Error = Refusal;

    fn serve(&self, ask: Ask) -> Result<Stages, Refusal> {
        let (tasks, hold) = self.staff.read(|index, roster| (index.shared(), roster.hold.clone()))?;
        let asked = tasks
            .iter()
            .filter(|task| task.open() && ask.task.as_ref().is_none_or(|id| task.id == id.as_str()));
        let asked: Vec<&Arc<Task>> = asked.collect();
        let ids: Vec<TaskId> = tasks
            .iter()
            .filter(|task| task.open())
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = self.questions.of(&ids)?;
        let unread = |error: StoreError| Refusal::new(format!("stages.read: {error}"));
        let waits = Waits::of(
            &tasks,
            |id| self.store.text(id, TaskFile::Plan),
            self.clock.now(),
            &questions,
        );
        let waits = waits.map_err(unread)?;

        let mut rows = Vec::new();
        let (mut open, mut merged) = (BTreeSet::new(), BTreeSet::new());
        let mut steps: BTreeMap<&str, RowSteps> = BTreeMap::new();
        let mut told = Told::default();
        for task in asked {
            match RowSteps::of(&*self.store, &task.id) {
                Ok(read) => drop(steps.insert(&task.id, read)),
                Err(error) => told.fails(&error),
            }
            for row in waits.rows(&task.id).iter().filter(|row| row.unfinished()) {
                let requests: Vec<&PullRequestRef> = requests(task, row.id()).collect();
                let (done, going): (Vec<_>, Vec<_>) = requests.iter().partition(|pr| task.merged(pr));
                merged.extend(done.into_iter().cloned());
                open.extend(going.into_iter().cloned());
                rows.push((task, row, requests));
            }
        }
        let reading = self.reading.lock().whole();
        self.open(&Vec::from_iter(open), &mut told)?;
        self.merged(&Vec::from_iter(merged), &mut told);
        drop(reading);

        let mut stages = Stages::default();
        for (task, row, prs) in rows {
            let known = |pr: &&PullRequestRef| match told.stands.get(*pr) {
                Some(stands) => Ok(RowRequest {
                    pr: (*pr).clone(),
                    stands: stands.clone(),
                }),
                None => Err(format!("nobody told of {pr}")),
            };
            let requests = match prs.iter().map(known).collect::<Result<Vec<_>, String>>() {
                Ok(requests) => requests,
                Err(why) => {
                    told.failed.get_or_insert(why);
                    continue;
                }
            };
            let mut stood = Stood::of(&waits.state(&task.id, row), &requests, moved(task, row, &prs));
            if hold.as_ref().is_some_and(|hold| hold.holds(&task.id, row.id())) {
                stood.next = Next::stopped(stood.next);
            }
            if let Ok(id) = task.id.parse() {
                let steps = steps.get(task.id.as_str()).and_then(|steps| steps.of_row(row.id()));
                let key = Subtask {
                    task: id,
                    row: row.id().to_owned(),
                };
                stages.rows.insert(key, Standing::of(&stood, &requests, steps));
            }
        }
        stages.failed = told.failed;
        Ok(stages)
    }
}
