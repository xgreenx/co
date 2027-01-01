//! The topic `runs` of `page.stream`: which tests go now, which wait and for how long, and how the last ones ended:
//! GitHub's checks at the head of each open request, and the runs in this machine's queue.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    ops::Not,
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    MemberName,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::{
    CheckStands,
    Ci,
    HeadCheck,
    Outcome,
};
use co_messages::members::KeptStaff;
use co_run::{
    End,
    Entry,
    Runs,
    Seen,
    State,
};
use co_shown::{
    Line,
    Screens,
};
use co_store::task::Task;
use jiff::{
    Span,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    link::PrLink,
    reader::Reader,
};

/// What the topic `runs` of `page.stream` is made of: the tests of the last [`TestRuns::HOURS`] hours, on GitHub and
/// here.
pub struct RunsRoute;

impl Route for RunsRoute {
    const NAME: &'static str = "page.runs";
    type Ask = ();
    type Answer = TestRuns;
    const WRITES: bool = false;
}

/// The tests that go, wait or ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestRuns {
    /// How far back it goes: older ends, and checks last read before it, are left out.
    pub since: At,
    /// The checks of each open request, by its link.
    pub requests: Vec<TestedRequest>,
    /// The runs of this machine's queue, by number, with the newest [`TestRuns::ENDED`] ends; none where the queue does not read.
    pub here: Option<Vec<QueuedRun>>,
}

impl TestRuns {
    /// How many hours back it goes.
    pub const HOURS: i64 = 3;
    /// How many of the queue's runs that ended it tells of, the newest.
    pub const ENDED: usize = 20;

    /// What an answer at `now` holds where no run and no check is known.
    pub(crate) fn none(now: Timestamp) -> TestRuns {
        TestRuns {
            since: TestRuns::since(now),
            requests: Vec::new(),
            here: None,
        }
    }

    /// The moment it goes back to at `now`.
    fn since(now: Timestamp) -> At {
        now.checked_sub(Span::new().hours(Self::HOURS))
            .unwrap_or(now)
            .into()
    }
}

/// An open request by its checks on GitHub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestedRequest {
    /// It and its checks.
    #[serde(flatten)]
    pub tested: Tested,
    /// When GitHub was last asked: what came after that is not known here.
    pub read: At,
}

/// An open request and its checks, wherever they were read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tested {
    /// It.
    pub pr: PrLink,
    /// Its title; none where the page may not show it, or the company did not open it.
    pub title: Option<Line>,
    /// The member who linked it to its task.
    pub owner: Option<MemberName>,
    /// Its task.
    pub task: Option<TaskId>,
    /// Whether every check that its base branch requires passed, so that what still goes holds nothing up.
    pub through: bool,
    /// Its checks; none that was skipped or given up.
    pub checks: Vec<ShownCheck>,
}

/// A check of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownCheck {
    /// Its name; none where the page may not show it.
    pub name: Option<Line>,
    /// How it stands.
    pub stands: Stands,
    /// Since when it waits or runs, or when one that ended started; none where GitHub gives no time.
    pub since: Option<At>,
    /// When it ended.
    pub ended: Option<At>,
}

/// How a check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    /// It waits to start.
    Waits,
    /// It runs.
    Runs,
    /// It passed.
    Passed,
    /// It failed.
    Failed,
}

/// A run in this machine's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedRun {
    /// Its number.
    pub id: u64,
    /// The member who asked for it.
    pub owner: Option<MemberName>,
    /// What it runs, and for what; none for a run of a task that the page never shows.
    pub what: Option<RunWork>,
    /// When it was asked for.
    pub added: At,
    /// When its turn came.
    pub started: Option<At>,
    /// When it ended, and how.
    pub ended: Option<RunEnd>,
}

/// What a run is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunWork {
    /// The task.
    pub task: Option<TaskId>,
    /// The repository.
    pub repo: Option<Line>,
    /// Whether it runs no command and only holds the queue.
    pub holds: bool,
    /// Whether it is a hint that its owner does not wait for; left out where the owner does.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub hint: bool,
    /// The command; none where it has none, or the page may not show it.
    pub command: Option<Line>,
    /// Why it goes before the others that wait.
    pub front: Option<Line>,
}

/// The end of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEnd {
    /// When.
    pub at: At,
    /// How.
    pub how: How,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// Its command passed, or a hold of the queue reached its time.
    Passed,
    /// Its command failed.
    Failed,
    /// GitHub had tested its commit, and its command did not run.
    Answered,
    /// Its command did not run, or somebody took it out.
    NotRun,
}

/// What GitHub last told of an open request's checks.
pub struct ToldChecks {
    /// The request.
    pub pr: PullRequestRef,
    /// Its checks.
    pub ci: Ci,
    /// When GitHub was asked.
    pub read: At,
}

/// The checks of requests as they are known without asking GitHub.
pub trait KnownChecks: Send + Sync {
    /// Those of each request that GitHub was asked about after `since`.
    fn told(&self, since: At) -> Vec<ToldChecks>;
}

/// The queue of this machine's runs.
pub trait RunQueue: Send + Sync {
    /// Its runs from number `from` on whose number `asked` names, each with where it stands.
    fn runs(
        &self,
        from: u64,
        asked: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<(Entry, State)>, Refusal>;

    /// The number of its oldest run that is open or was added at `since` or later, by what it knows without reading the
    /// others.
    fn begins(&self, since: At) -> Result<u64, Refusal>;
}

impl RunQueue for Runs {
    fn runs(
        &self,
        from: u64,
        asked: &dyn Fn(u64) -> bool,
    ) -> Result<Vec<(Entry, State)>, Refusal> {
        let seen = self.only(from, asked).map_err(Refusal::of)?;
        Ok(seen
            .into_iter()
            .map(|Seen { entry, state, .. }| (entry, state))
            .collect())
    }

    fn begins(&self, since: At) -> Result<u64, Refusal> {
        Runs::begins(self, since).map_err(Refusal::of)
    }
}

/// The task of a request.
struct Linked {
    /// Its id.
    task: String,
    /// Its title.
    title: String,
    /// Who linked the request to it.
    by: String,
}

/// The daemon's answer to [`RunsRoute`].
pub struct RecentRuns {
    /// The checks on GitHub.
    checks: Arc<dyn KnownChecks>,
    /// The runs here; none where the queue did not open.
    queue: Option<Arc<dyn RunQueue>>,
    /// The members, and which requests have settled.
    staff: Arc<KeptStaff>,
    /// The judge of what the page never shows.
    screens: Arc<dyn Screens>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// The runs that ended, which no ask reads twice.
    over: Mutex<Over>,
}

/// The runs that ended.
#[derive(Default)]
struct Over {
    /// The number from which the queue is read: each run before it has ended and is known; none before the first ask,
    /// which begins where [`RunQueue::begins`] says.
    from: Option<u64>,
    /// The number of each other one.
    ids: BTreeSet<u64>,
    /// Those that an answer may still tell of.
    recent: BTreeMap<u64, (Entry, RunEnd)>,
}

impl RecentRuns {
    /// The answer over `checks` and `queue`, for the members of `staff`, as `screens` judges it.
    pub fn of(
        checks: Arc<dyn KnownChecks>,
        queue: Option<Arc<dyn RunQueue>>,
        staff: Arc<KeptStaff>,
        screens: Arc<dyn Screens>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> RecentRuns {
        RecentRuns {
            checks,
            queue,
            staff,
            screens,
            clock,
            over: Mutex::default(),
        }
    }

    /// Each run that waits, runs or ended after `since`, by number, with its end.
    fn queued(
        &self,
        queue: &dyn RunQueue,
        since: At,
    ) -> Result<Vec<(Entry, Option<RunEnd>)>, Refusal> {
        let mut over = self.over.lock().whole();
        let start = match over.from {
            Some(from) => from,
            None => queue.begins(since)?,
        };
        let seen = queue.runs(start, &|id| !over.ids.contains(&id))?;
        let next = seen.iter().map(|(entry, _)| entry.id + 1).max();
        let mut open = Vec::new();
        for (entry, state) in seen {
            if state.open() {
                open.push((entry, None));
                continue;
            }
            over.ids.insert(entry.id);
            if let Some(end) = RunEnd::of(&entry, &state) {
                over.recent.insert(entry.id, (entry, end));
            }
        }
        let first = open.iter().map(|(entry, _)| entry.id).min();
        let from = first.unwrap_or(start.max(next.unwrap_or(0)));
        over.from = Some(from);
        over.ids = over.ids.split_off(&from);
        over.recent.retain(|_, (_, end)| end.at >= since);
        // A long run may end after many that were asked for later.
        let mut ends: Vec<(At, u64)> = over
            .recent
            .iter()
            .map(|(id, (_, end))| (end.at, *id))
            .collect();
        ends.sort_unstable();
        for (_, id) in ends.iter().rev().skip(TestRuns::ENDED) {
            over.recent.remove(id);
        }
        let ended = over
            .recent
            .values()
            .map(|(entry, end)| (entry.clone(), Some(end.clone())));
        open.extend(ended);
        drop(over);
        open.sort_unstable_by_key(|(entry, _)| entry.id);
        Ok(open)
    }
}

impl Serves for RecentRuns {
    type Route = RunsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<TestRuns, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let since = TestRuns::since(self.clock.now());
        let queued = self.queue.as_deref().and_then(|queue| {
            self.queued(queue, since)
                .inspect_err(
                    |error| tracing::warn!(%error, "page.stream: the queue does not read"),
                )
                .ok()
        });
        let asked: BTreeSet<&TaskId> = queued
            .iter()
            .flatten()
            .filter_map(|(entry, _)| entry.what.task.as_ref())
            .collect();
        let told = self.checks.told(since);
        let known: HashSet<&PullRequestRef> = told.iter().map(|told| &told.pr).collect();
        let (settled, titles, mut links) = self.staff.read(|index, _| {
            let settled = index.tasks().flat_map(Task::settled_prs);
            let settled: HashSet<PullRequestRef> =
                settled.map(|(pr, _)| pr.clone()).collect();
            let titled = asked.iter().filter_map(|id| index.task(id));
            let titles: BTreeMap<String, String> = titled
                .map(|task| (task.id.clone(), task.title.clone()))
                .collect();
            // The open task of a request counts before a closed one.
            let closed = index.tasks().filter(|task| !task.open());
            let mut links: HashMap<PullRequestRef, Linked> = HashMap::new();
            for task in index.open().chain(closed) {
                let shown = task.prs.iter();
                let shown =
                    shown.filter_map(|(name, by)| Some((task.shown_by(name)?, by)));
                for (pr, by) in shown.filter(|(pr, _)| known.contains(pr)) {
                    links.entry(pr.clone()).or_insert_with(|| Linked {
                        task: task.id.clone(),
                        title: task.title.clone(),
                        by: by.clone(),
                    });
                }
            }
            (settled, titles, links)
        })?;
        drop(known);
        let mut requests: Vec<TestedRequest> = told
            .into_iter()
            .filter(|told| !settled.contains(&told.pr))
            .filter_map(|told| {
                let linked = links.remove(&told.pr);
                reader.tested(told, linked)
            })
            .filter(|request| {
                request
                    .tested
                    .checks
                    .iter()
                    .any(|check| check.ended.is_none_or(|at| at >= since))
            })
            .collect();
        requests.sort_unstable_by(|a, b| a.tested.pr.cmp(&b.tested.pr));
        let here = queued.map(|queued| {
            let shown = queued.into_iter().map(|(entry, end)| {
                let title = entry
                    .what
                    .task
                    .as_ref()
                    .and_then(|task| titles.get(task.as_str()));
                reader.queued(entry, end, title.map(String::as_str))
            });
            shown.collect()
        });
        Ok(TestRuns {
            since,
            requests,
            here,
        })
    }
}

impl RunEnd {
    /// The end of the run of `entry`, which is over by `state`; none for one whose process ended without a word, which
    /// nobody knows the time of.
    fn of(entry: &Entry, state: &State) -> Option<RunEnd> {
        let how = match state {
            State::Ended(end) if end.failed() => How::Failed,
            State::Ended(End::Passed | End::Released) => How::Passed,
            State::Ended(End::Answered(_)) => How::Answered,
            State::Ended(_) | State::Out { .. } => How::NotRun,
            State::Waiting | State::AtLock | State::Running | State::Died { .. } => {
                return None
            }
        };
        let at = match state {
            State::Out { out, .. } => out.at,
            _ => entry.ended?,
        };
        Some(RunEnd { at, how })
    }
}

impl Reader {
    /// `told` as the page shows it, a request of the task `linked`; none where it never shows the request or that task.
    fn tested(
        &self,
        ToldChecks { pr, ci, read }: ToldChecks,
        linked: Option<Linked>,
    ) -> Option<TestedRequest> {
        let texts = linked
            .iter()
            .flat_map(|linked| [linked.task.as_str(), &linked.title]);
        if !self.may_link(&pr) || self.screen.names(texts, slice::from_ref(&pr.repo)) {
            return None;
        }
        let repos = slice::from_ref(&pr.repo);
        let title = ci.ours().then(|| self.line(&ci.title, repos)).flatten();
        let through = !ci.required.is_empty()
            && ci.required.iter().all(|name| ci.passed.contains(name));
        let checks = ci
            .checks
            .iter()
            .filter_map(|check| self.check(check, repos))
            .collect();
        let tested = Tested {
            title,
            owner: linked.as_ref().and_then(|linked| self.named(&linked.by)),
            task: linked.and_then(|linked| linked.task.parse().ok()),
            through,
            checks,
            pr: pr.into(),
        };
        Some(TestedRequest { tested, read })
    }

    /// `check` of a request of `repos`; none for one that ended and said nothing of the commit.
    fn check(
        &self,
        HeadCheck { name, stands }: &HeadCheck,
        repos: &[Repo],
    ) -> Option<ShownCheck> {
        let (stands, since, ended) = match *stands {
            CheckStands::Waits(since) => (Stands::Waits, since, None),
            CheckStands::Runs(since) => (Stands::Runs, since, None),
            CheckStands::Ended {
                outcome,
                started,
                ended,
            } => {
                let stands = match outcome? {
                    Outcome::Passed => Stands::Passed,
                    Outcome::Failed => Stands::Failed,
                };
                (stands, started, ended)
            }
        };
        Some(ShownCheck {
            name: self.line(name, repos),
            stands,
            since,
            ended,
        })
    }

    /// The run of `entry` as the page shows it, for the task called `title`: only that it goes, where the page never
    /// shows that task or what the run says of itself.
    fn queued(
        &self,
        entry: Entry,
        ended: Option<RunEnd>,
        title: Option<&str>,
    ) -> QueuedRun {
        let Entry {
            id,
            what,
            added,
            started,
            ..
        } = entry;
        let repos = what.repo.as_slice();
        let command = what.said();
        let texts = [
            what.task.as_ref().map(TaskId::as_str),
            title,
            Some(command.as_str()),
            what.front.as_deref(),
        ];
        let shown = !self.screen.names(texts.into_iter().flatten(), repos);
        let hint = !what.is_awaited();
        let work = shown.then(|| RunWork {
            repo: what
                .repo
                .as_ref()
                .and_then(|repo| self.line(repo.name(), repos)),
            holds: what.command.is_empty(),
            hint,
            command: self.line(&command, repos),
            front: what.front.as_deref().and_then(|why| self.line(why, repos)),
            task: what.task,
        });
        QueuedRun {
            id,
            owner: self.named(&what.owner),
            what: work,
            added,
            started,
            ended,
        }
    }
}
