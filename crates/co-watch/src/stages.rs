//! `stages.read`: how far each open row of the plans is, and what comes next for it. It is worked out at each ask, from
//! the store, from what the daemon last heard of GitHub, and from the commit this program was built at. No ask waits for
//! GitHub.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use co_core::company::PROGRAM_REPOSITORY;
use co_core::daemon::{Route, Serves};
use co_core::{
    At, Build, Clock, Config, PrState, PullRequestRef, Refusal, ScopedAnswer as _, Sha, StaffLimits, TaskId, Whole as _,
};
use co_github::{Checks, GitHub, GitHubError};
use co_ledger::times::Times;
use co_messages::members::KeptStaff;
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::room::{Part, Room};
use co_store::order::Subtask;
use co_store::raised::TellsQuestions as _;
use co_store::roster::Roster;
use co_store::steps::{RowSteps, Steps};
use co_store::store::{ReadStore, StoreError};
use co_store::task::{ChangedPaths, Task, TaskFile, Tasks as _};
use co_store::{Lacks, Next, Requested, Row, RowRequest, Served, Stage, Stood, Waits};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::hook::left::{Left, Reviewed};
use crate::standings::{OpenRequests, Told as Kept};
use crate::taken::{Taken, TimeUsed};

/// From how many minutes on an answer says how old it is: without an event the daemon looks at GitHub each five.
const OLD: i64 = 6;
/// How many merges GitHub is asked about side by side.
const AT_ONCE: usize = 8;
/// How long a merge that GitHub did not tell of waits to be asked for again.
const PERIOD: Duration = Duration::from_secs(5 * 60);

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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stages {
    /// Each row; one whose requests nobody told of is left out.
    pub rows: BTreeMap<Subtask, Standing>,
    /// Why some are left out.
    pub failed: Option<String>,
    /// When GitHub was last looked at for them.
    pub at: At,
}

/// Where a row stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// How far it is.
    pub stage: Stage,
    /// How many of its steps are done; none for a row without steps.
    pub steps: Option<StepsDone>,
    /// Its time, and what it used of it; none for one that nobody took or whose points give no time.
    pub time: Option<TimeUsed>,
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
    fn of(stood: &Stood, requests: &[RowRequest], steps: Option<&Steps>, time: Option<TimeUsed>) -> Standing {
        let mut requests: Vec<&RowRequest> = requests.iter().collect();
        requests.sort_by_key(|one| matches!(one.stands, Requested::Merged(_)));
        Standing {
            stage: stood.next.stage(),
            steps: steps.map(StepsDone::from),
            time,
            next: stood.next.to_string(),
            merged: stood.merged,
            requests: requests.into_iter().map(|one| one.pr.clone()).collect(),
            moved: stood.moved,
        }
    }
}

impl fmt::Display for Standing {
    /// `in review, 3 of 5 steps done, 40 min of 55 min used, 15 min left: approves by architect; 1 of 2 requests merged; last change 2026-12-24T09:30:00+00:00; <links>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.stage)?;
        if let Some(StepsDone { done, all }) = self.steps {
            write!(f, ", {done} of {all} steps done")?;
        }
        if let Some(time) = &self.time {
            write!(f, ", {time}")?;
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
    /// How old they are at `now`, in words; none before [`OLD`].
    pub fn old(&self, now: Timestamp) -> Option<String> {
        let minutes = now.duration_since(self.at.into()).as_mins();
        (minutes >= OLD).then(|| format!("as GitHub stood {minutes} min ago"))
    }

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

/// The `stages.read` route's handler. An ask reads memory and the store alone; [`StageReads::follow`] asks GitHub.
pub struct StageReads<G> {
    /// The tasks and the roster.
    pub staff: Arc<KeptStaff>,
    /// The plans.
    pub store: Arc<ReadStore>,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// Where it is read whether a program holds a merge.
    pub github: Arc<G>,
    /// Which approves a request needs.
    pub config: Config,
    /// The settings, whose table of times each ask reads.
    pub build: Build,
    /// Who is off the staff.
    pub limits: Arc<StaffLimits>,
    /// What tells of a change of the tasks, and holds the questions that rows wait for.
    pub room: Arc<Room>,
    /// The commit this program was built at; none for a development build, which passes for the newest.
    pub built: Option<String>,
    /// What GitHub said of each merge it was asked about.
    pub held: Mutex<HashMap<PullRequestRef, Learned>>,
    /// The clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// What an ask whether this program holds a merge came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Learned {
    /// GitHub told it, and it never changes while the program runs.
    Holds(bool),
    /// GitHub did not tell it at this moment.
    Failed(Timestamp),
}

impl Learned {
    /// Whether GitHub is asked again at `now`.
    fn is_due(self, now: Timestamp) -> bool {
        match self {
            Learned::Holds(_) => false,
            Learned::Failed(at) => now.duration_since(at).unsigned_abs() >= PERIOD,
        }
    }
}

/// The files of a request as the daemon keeps them.
struct KeptPaths<'a>(Option<&'a [String]>);

impl ChangedPaths for KeptPaths<'_> {
    fn paths(&self, _: &PullRequestRef) -> Result<Option<Vec<String>>, GitHubError> {
        Ok(self.0.map(<[String]>::to_vec))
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

/// An open row and its requests.
struct OpenRow<'t> {
    task: &'t Task,
    row: &'t Row,
    requests: Vec<&'t PullRequestRef>,
}

impl OpenRow<'_> {
    /// Its time by `times` and what it used of it at `now`, `plan` being its task's; one whose requests all merged used it
    /// until the last merge since its take.
    fn time(&self, times: &Times, plan: &[Row], roster: &Roster, now: Timestamp) -> Option<TimeUsed> {
        let taken = Taken::of(self.task, self.row.id())?;
        let given = taken.given(times, plan)?;
        // A merge from before the take ended somebody's time before.
        let since: Timestamp = taken.take.at.into();
        let merges = self.requests.iter().map(|pr| {
            let settled = self.task.settled.get(*pr)?;
            Some(Timestamp::from(settled.at))
        });
        let merges: Option<Vec<Timestamp>> = merges.collect();
        let own = merges.into_iter().flatten().filter(|merged| *merged >= since);
        let until = own.max().unwrap_or(now);
        let used = taken.clock(self.row, roster, Vec::new(), until).used().into();
        Some(TimeUsed { given, used })
    }
}

impl<G> StageReads<G> {
    /// How each open one of `prs` stands, by its checks and its approves as `kept` holds them.
    fn open(&self, prs: &BTreeSet<PullRequestRef>, kept: &Kept, told: &mut Told) -> Result<(), Refusal> {
        let known = prs.iter().filter_map(|pr| {
            let standing = kept.of(pr)?;
            Some((pr, standing, standing.ci.as_ref()?))
        });
        let known: Vec<_> = known.collect();
        let reviewed: Vec<Option<Reviewed>> = self.staff.read(|index, roster| {
            let gone = roster.gone(&self.limits);
            let of =
                |(pr, ..): &(&PullRequestRef, _, _)| Reviewed::of(pr, "", (index, roster), gone.clone(), &self.config);
            known.iter().map(of).collect()
        })?;
        for ((pr, standing, ci), reviewed) in known.into_iter().zip(reviewed) {
            if ci.draft {
                told.stands.insert(pr.clone(), Requested::Draft);
                continue;
            }
            let Some(reviewed) = reviewed else { continue };
            let left = reviewed.left(
                &ci.head,
                &self.config,
                &KeptPaths(standing.files().as_deref()),
                &mut kept.carried(),
            );
            let lacks = match left {
                Ok(Left::Changes(_)) => Lacks::Changes,
                Ok(Left::Reviews(groups)) => Lacks::Approves(groups.unwrap_or_default()),
                Ok(Left::Line(_) | Left::Ready) => Lacks::Nothing,
                Err(error) => {
                    told.fails(&format!("{pr}: {error}"));
                    continue;
                }
            };
            let checks = Checks::from(ci);
            told.stands.insert(pr.clone(), Requested::Open { checks, lacks });
        }
        Ok(())
    }

    /// Whether each merged one of `prs` serves: this program tells it for its own repository alone, and a development
    /// build passes for the newest. One that nobody read yet is left out.
    fn merged(&self, prs: &BTreeSet<PullRequestRef>, told: &mut Told) {
        let held = self.held.lock().whole();
        told.stands.extend(prs.iter().filter_map(|pr| {
            let served = match held.get(pr) {
                _ if pr.repo.as_str() != PROGRAM_REPOSITORY => Served::Untold,
                _ if self.built.is_none() => Served::Held,
                Some(Learned::Holds(true)) => Served::Held,
                Some(Learned::Holds(false)) => Served::Lacking,
                Some(Learned::Failed(_)) | None => return None,
            };
            Some((pr.clone(), Requested::Merged(served)))
        }));
    }
}

impl<G: GitHub + Send + Sync + 'static> StageReads<G> {
    /// Learns from now on, on a thread of its own, which merges this program holds: at once, after each change of the
    /// tasks, and after [`PERIOD`] for one that GitHub did not tell.
    pub fn follow(self: Arc<Self>) -> io::Result<()> {
        let learning = move || {
            loop {
                let seen = self.room.moves(Part::Store);
                if let Err(error) = self.learn() {
                    tracing::warn!(%error, "co_watch::stages: whether this program holds a merge was not told");
                }
                let moved = |_: &Mailroom| (self.room.moves(Part::Store) != seen).then_some(());
                self.room.wait(Instant::now() + PERIOD, moved);
            }
        };
        thread::Builder::new()
            .name("co stages".to_owned())
            .spawn(learning)
            .map(drop)
    }

    /// Reads and keeps whether this program holds each merge that an open row stands on, asking again after [`PERIOD`]
    /// where GitHub did not tell.
    pub fn learn(&self) -> Result<(), Refusal> {
        let Some(built) = &self.built else { return Ok(()) };
        let merges: BTreeSet<PullRequestRef> = self.staff.read(|index, _| {
            let open = index.tasks().filter(|task| task.open());
            let linked = open.flat_map(|task| task.pr_rows.keys().filter(|pr| task.merged(pr)));
            linked
                .filter(|pr| pr.repo.as_str() == PROGRAM_REPOSITORY)
                .cloned()
                .collect()
        })?;
        let now = self.clock.now();
        let due: Vec<PullRequestRef> = {
            let mut held = self.held.lock().whole();
            let due = |pr: &PullRequestRef| held.get(pr).is_none_or(|learned| learned.is_due(now));
            let due: Vec<_> = merges.into_iter().filter(due).collect();
            // Failed until told: whichever read below fails, the next ask waits.
            held.extend(due.iter().map(|pr| (pr.clone(), Learned::Failed(now))));
            due
        };
        if due.is_empty() {
            return Ok(());
        }
        let mut merges = self
            .github
            .settlements(&due)?
            .into_iter()
            .filter_map(|(pr, settlement)| {
                let commit = settlement.commit?;
                Some((pr, commit))
            });
        let ask = |(pr, commit): (PullRequestRef, Sha)| -> Result<(), GitHubError> {
            let holds = self.github.contains(&pr.repo, &commit, built)?;
            self.held.lock().whole().insert(pr, Learned::Holds(holds));
            Ok(())
        };
        let mut last = Ok(());
        loop {
            let some: Vec<_> = merges.by_ref().take(AT_ONCE).collect();
            if some.is_empty() {
                return last;
            }
            thread::scope(|scope| {
                let asked: Vec<_> = some.into_iter().map(|merge| scope.spawn(|| ask(merge))).collect();
                for error in asked.into_iter().filter_map(|one| one.joined().err()) {
                    last = Err(error.into());
                }
            });
        }
    }
}

// Not over `G: GitHub`: so an ask that reads GitHub does not compile.
impl<G: Send + Sync> Serves for StageReads<G> {
    type Route = StagesRoute;
    type Error = Refusal;

    fn serve(&self, ask: Ask) -> Result<Stages, Refusal> {
        let kept = self.standings.told();
        let Some(at) = kept.at() else {
            return Err(Refusal::new("GitHub is still being read"));
        };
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
        let questions = self.room.of(&ids)?;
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
                rows.push(OpenRow { task, row, requests });
            }
        }
        self.open(&open, &kept, &mut told)?;
        self.merged(&merged, &mut told);

        let times = Times::of(&self.build).unwrap_or_else(|error| {
            told.fails(&error);
            None
        });
        let now = self.clock.now();
        let used: Vec<Option<TimeUsed>> = self.staff.read(|_, roster| {
            let used = |one: &OpenRow| one.time(times.as_ref()?, waits.rows(&one.task.id), roster, now);
            rows.iter().map(used).collect()
        })?;

        let mut rows_told = BTreeMap::new();
        for (one, used) in rows.into_iter().zip(used) {
            let OpenRow {
                task,
                row,
                requests: prs,
            } = one;
            let known = |pr: &&PullRequestRef| match told.stands.get(*pr) {
                Some(stands) => Ok(RowRequest {
                    pr: (*pr).clone(),
                    stands: stands.clone(),
                }),
                None if kept.of(pr).is_some() => Err(format!("GitHub tells nothing of the checks of {pr}")),
                None => Err(format!("{pr} is not read yet")),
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
                rows_told.insert(key, Standing::of(&stood, &requests, steps, used));
            }
        }
        Ok(Stages {
            rows: rows_told,
            failed: told.failed,
            at: at.into(),
        })
    }
}
