//! `stages.read`: how far each open row of the plans is, and what comes next for it. It is worked out at each ask, from
//! the store, from what the daemon last heard of GitHub, and from the commit this program was built at. No ask waits for
//! GitHub.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
    io,
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Build,
    Clock,
    OneLine as _,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
    Whole as _,
    company::PROGRAM_REPOSITORY,
    daemon::Serves,
};
use co_github::{
    Checks,
    GitHub,
    Part as Worker,
};
use co_ledger::{
    stages::{
        Ask,
        LateAnswer,
        Stages,
        StagesRoute,
        Standing,
        TimeUsed,
    },
    times::Times,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        room::{
            Part,
            Room,
        },
    },
};
use co_store::{
    Lacks,
    Next,
    Requested,
    Row,
    RowRequest,
    Served,
    Stood,
    Waits,
    large_row::LargeRow,
    order::Subtask,
    raised::TellsQuestions as _,
    roster::Hold,
    settings::Settings,
    steps::RowSteps,
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Helped,
        Of,
        Task,
        Tasks as _,
        Uncovered,
    },
};
use jiff::Timestamp;

use crate::{
    hook::left::{
        Left,
        Reviewed,
    },
    placeline::{
        Finished,
        PlaceLine,
    },
    program::Program,
    rowruns::RowRuns,
    standings::{
        OpenRequests,
        Told as Kept,
    },
    taken::{
        Rests,
        Taken,
    },
    unsaid::{
        KnowsYes,
        Unasked,
        Words,
    },
};

mod last;

pub use last::LastTold;

/// How long a merge that GitHub did not tell of waits to be asked for again.
const PERIOD: Duration = Duration::from_secs(5 * 60);

/// The `stages.read` route's handler. An ask reads memory and the store alone; [`StageReads::follow`] asks GitHub.
pub struct StageReads<G> {
    /// The tasks and the roster.
    pub staff: Arc<KeptStaff>,
    /// The plans.
    pub store: Arc<ReadStore>,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// Tells the commit of each merge.
    pub github: Arc<G>,
    /// What the owner's decisions say of the requests that name them.
    pub yes: Arc<dyn KnowsYes>,
    /// Which approves a request needs, and who is off the staff.
    pub settings: Settings,
    /// The settings, whose table of times each ask reads.
    pub build: Build,
    /// What tells of a change of the tasks, and holds the questions that rows wait for.
    pub room: Arc<Room>,
    /// Tells whether this program holds a merge; none for a development build, which passes for the newest.
    pub program: Option<Arc<dyn Program>>,
    /// What was told of each merge asked about.
    pub held: Mutex<HashMap<PullRequestRef, Learned>>,
    /// The finished changes that wait for a place among the ready requests.
    pub line: Arc<PlaceLine>,
    /// When the runs of each row waited and went.
    pub runs: Arc<RowRuns>,
    /// How far each row was when it was last told.
    pub last: LastTold,
    /// The clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

/// What an ask whether this program holds a merge came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Learned {
    /// It was told, and it never changes while the program runs.
    Holds(bool),
    /// It was not told at this moment.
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

/// What a task holds of one of its rows.
pub(crate) trait OfRow {
    /// The requests that are for `row` and neither closed nor linked elsewhere since.
    fn links_of<'t>(&'t self, row: &str) -> impl Iterator<Item = &'t PullRequestRef>;
}

impl OfRow for Task {
    fn links_of<'t>(&'t self, row: &str) -> impl Iterator<Item = &'t PullRequestRef> {
        let shown = self
            .requests_of(row, Of::Work)
            .filter_map(|name| self.shown_by(name));
        shown.filter(|pr| {
            let settled = self.settled.get(*pr).map(|settled| settled.body.state);
            settled != Some(PrState::Closed)
        })
    }
}

/// A member at work in a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Author<'a> {
    pub(crate) name: &'a str,
    pub(crate) repo: &'a Repo,
}

impl Author<'_> {
    /// Whether `row` of `task` is theirs there and has no request yet.
    pub(crate) fn may_send(self, task: &Task, row: &Row) -> bool {
        let theirs = task.take_of(row).is_some_and(|take| {
            let there = take.repos.is_empty() || take.repos.contains(self.repo);
            take.name == self.name && there
        });
        theirs && task.links_of(row.id()).next().is_none()
    }
}

/// The rows whose finished branch waits for a place and has no request yet, each by its task and its id.
struct Resting<'t>(BTreeSet<(&'t str, &'t str)>);

impl<'t> Resting<'t> {
    /// Those of the branches in `waiting`, by the open `tasks` and what each row `waits` for. The row of a branch that
    /// joined the line while its author had several without a request is known once no more of them are left to write
    /// than such branches wait. A row that `hold` stops is not to be written.
    fn of(
        waiting: &'t [Finished],
        tasks: &'t [Arc<Task>],
        waits: &'t Waits,
        hold: Option<&Hold>,
    ) -> Resting<'t> {
        let mut rows = BTreeSet::new();
        let mut unclear: BTreeMap<Author<'t>, usize> = BTreeMap::new();
        for one in waiting.iter().filter(|one| one.own.is_none()) {
            let author = Author {
                name: &one.name,
                repo: &one.repo,
            };
            if one.rows.is_empty() {
                *unclear.entry(author).or_default() += 1;
            }
            let own = one.rows.iter().map(|one| &one.row);
            rows.extend(own.map(|row| (row.task.as_str(), row.row.as_str())));
        }
        for (author, branches) in unclear {
            let left = tasks.iter().filter(|task| task.open()).flat_map(|task| {
                let left = waits.rows(&task.id).iter().filter(|row| {
                    row.open()
                        && author.may_send(task, row)
                        && Next::of(&waits.state(&task.id, row), &[], None) == Next::Write
                        && !hold.is_some_and(|hold| hold.stops(task, row))
                });
                left.map(|row| (task.id.as_str(), row.id()))
            });
            let left: Vec<_> = left.filter(|row| !rows.contains(row)).collect();
            if left.len() <= branches {
                rows.extend(left);
            }
        }
        Resting(rows)
    }

    fn holds(&self, task: &Task, row: &Row) -> bool {
        self.0.contains(&(task.id.as_str(), row.id()))
    }
}

/// When a row last moved.
trait Moved {
    /// When something of `row` last changed: its take, a link, a verdict or the end of a request.
    fn moved(&self, row: &Row, requests: &[&PullRequestRef]) -> Option<At>;
}

impl Moved for Task {
    fn moved(&self, row: &Row, requests: &[&PullRequestRef]) -> Option<At> {
        let taken = self.row_takes.get(row.id()).map(|take| take.at);
        let of_requests = requests.iter().flat_map(|pr| {
            let thread = self.thread(&(*pr).into());
            let said = thread.last().map(|entry| entry.event.at);
            let settled = self.settled.get(*pr).map(|settled| settled.at);
            let joined = self.join_of(*pr, row.id()).map(|join| join.at);
            [said, settled, self.linked_at(*pr).max(joined)]
        });
        of_requests.flatten().chain(taken).max()
    }
}

/// An open row and its requests.
struct OpenRow<'t> {
    task: &'t Task,
    row: &'t Row,
    requests: Vec<&'t PullRequestRef>,
}

impl OpenRow<'_> {
    /// Whether `pr` is the request of another task or member, who has a row of their own in it and took this one's change
    /// in.
    fn is_taken_in(&self, pr: &PullRequestRef) -> bool {
        if !self.task.prs.contains_key(pr) {
            return true;
        }
        let taker =
            |row: &str| self.task.row_takes.get(row).map(|take| take.name.as_str());
        let author = self.task.self_reviewer(pr);
        let author = author
            .map(|member| self.task.names.get(member).map_or(member, String::as_str));
        let theirs = |row: &String| taker(row).is_some_and(|taker| Some(taker) == author);
        taker(self.row.id()).is_some_and(|own| Some(own) != author)
            && self.task.rows_of(pr, Of::Any).iter().any(theirs)
    }

    /// Its time by `times` and what it used of it at `now`, `plan` being its task's. One whose requests all merged used it
    /// until the last merge, and none at all where it was taken after that: the wait for a version and a look is nobody's
    /// work. A request opened after the take starts the time again.
    fn time(
        &self,
        times: &Times,
        plan: &[Row],
        rests: Rests<'_>,
        now: Timestamp,
    ) -> Option<TimeUsed> {
        let taken = Taken::of(self.task, self.row.id())?;
        let given = taken.given(times, plan)?;
        let since: Timestamp = taken.take.at.into();
        let merges = self.requests.iter().map(|pr| {
            let settled = self.task.settled.get(*pr)?;
            Some(Timestamp::from(settled.at))
        });
        let merges: Option<Vec<Timestamp>> = merges.collect();
        let last = merges.and_then(|merges| merges.into_iter().max());
        // A row taken again after its merge counts nothing until a new request opens.
        let until = last.map_or(now, |last| last.max(since));
        let turned = taken.turned(self.row, rests, until);
        Some(TimeUsed::of(given, &turned, last, until))
    }
}

impl<G> StageReads<G> {
    /// How each open one of `prs` stands, by its checks and its approves as `kept` holds them, and by who is `waiting` for
    /// a place.
    fn open(
        &self,
        prs: &BTreeSet<PullRequestRef>,
        kept: &Kept,
        waiting: &[Finished],
        told: &mut Told,
    ) -> Result<(), Refusal> {
        let known = prs.iter().filter_map(|pr| {
            let standing = kept.of(pr)?;
            Some((pr, standing, standing.ci.as_ref()?))
        });
        let known: Vec<_> = known.collect();
        let set = self.settings.now();
        let reviewed: Vec<Option<Reviewed>> = self.staff.read(|index, roster| {
            let gone = roster.gone(&set.limits);
            let of = |(pr, ..): &(&PullRequestRef, _, _)| {
                Reviewed::of(pr, "", (index, roster), &gone, &set.config)
            };
            known.iter().map(of).collect()
        })?;
        for ((pr, standing, ci), reviewed) in known.into_iter().zip(reviewed) {
            if ci.draft {
                let in_line = |one: &Finished| {
                    one.own.as_ref() == Some(pr) && one.tip.head == ci.head
                };
                let stands = match waiting.iter().any(in_line) {
                    true => Requested::InLine,
                    false => Requested::Draft,
                };
                told.stands.insert(pr.clone(), stands);
                continue;
            }
            let Some(reviewed) = reviewed else { continue };
            let listed = standing.whole_files();
            let words = Words {
                yes: &Unasked {
                    yes: &*self.yes,
                    listed: listed.is_some(),
                },
                config: &set.config,
            };
            let diffs = || Ok(listed.flatten());
            let at = (&ci.head, &words);
            let left = reviewed.left(at, standing, diffs, &mut kept.carried());
            let lacks = match left {
                Ok(Left::Changes) => Lacks::Changes,
                Ok(Left::Reviews(groups)) => Lacks::Approves(groups),
                Ok(Left::Word(unsaid)) => match unsaid.roles {
                    // Its author names another decision, or leaves out what this one lacks.
                    roles if roles.iter().any(Uncovered::is_denied) => Lacks::Changes,
                    roles => Lacks::Approves(
                        roles.iter().map(|one| vec![one.role.to_owned()]).collect(),
                    ),
                },
                Ok(Left::Line(_)) => Lacks::Nothing,
                Err(error) => {
                    told.fails(&format!("{pr}: {error}"));
                    continue;
                }
            };
            let checks = Checks::from(ci);
            told.stands
                .insert(pr.clone(), Requested::Open { checks, lacks });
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
                _ if self.program.is_none() => Served::Held,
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
                if let Err(error) = Worker::here().does(|| self.learn()) {
                    tracing::warn!(%error, "co_watch::stages: whether this program holds a merge was not told");
                }
                let moved =
                    |_: &Mailroom| (self.room.moves(Part::Store) != seen).then_some(());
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
        let Some(program) = &self.program else {
            return Ok(());
        };
        let merges: BTreeSet<PullRequestRef> = self.staff.read(|index, _| {
            let open = index.tasks().filter(|task| task.open());
            let linked = open.flat_map(|task| {
                let merged = task
                    .requests_with_rows(Of::Work)
                    .filter(|(pr, _)| task.merged(*pr));
                merged.filter_map(|(name, _)| task.shown_by(name))
            });
            linked
                .filter(|pr| pr.repo.as_str() == PROGRAM_REPOSITORY)
                .cloned()
                .collect()
        })?;
        let now = self.clock.now();
        let due: Vec<PullRequestRef> = {
            let mut held = self.held.lock().whole();
            let due = |pr: &PullRequestRef| {
                held.get(pr).is_none_or(|learned| learned.is_due(now))
            };
            let due: Vec<_> = merges.into_iter().filter(due).collect();
            // Failed until told: whichever read below fails, the next ask waits.
            held.extend(due.iter().map(|pr| (pr.clone(), Learned::Failed(now))));
            due
        };
        if due.is_empty() {
            return Ok(());
        }
        let mut news = false;
        let (settled, unread) = self.github.settlements(&due)?.apart();
        let learned: Result<(), Refusal> =
            settled.into_iter().try_for_each(|(pr, settlement)| {
                if let Some(commit) = settlement.commit {
                    let holds = program.holds(&commit)?;
                    self.held.lock().whole().insert(pr, Learned::Holds(holds));
                    news = true;
                }
                Ok(())
            });
        // Before a failure too: what was learned until then shows already.
        if news {
            self.room.moved(Part::Served);
        }
        learned?;
        match unread.is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!("not every merge was read: {unread}"))),
        }
    }
}

// Not over `G: GitHub`: so an ask that reads GitHub does not compile.
impl<G: Send + Sync> Serves for StageReads<G> {
    type Route = StagesRoute;
    type Error = Refusal;

    fn serve(&self, ask: Ask) -> Result<Stages, Refusal> {
        self.told(&ask, true)
    }
}

impl<G> StageReads<G> {
    /// How far each open row is, without its time: whoever asks what a member works on next reads none, and counting it
    /// costs more than all the rest.
    pub fn untimed(&self) -> Result<Stages, Refusal> {
        self.told(&Ask { task: None }, false)
    }

    /// The time of each of `rows` and what it used of it by now: none where the table of times does not read, which `told`
    /// then says.
    fn used(
        &self,
        rows: &[OpenRow<'_>],
        tasks: &[Arc<Task>],
        waits: &Waits,
        told: &mut Told,
    ) -> Result<Vec<Option<TimeUsed>>, Refusal> {
        let times = Times::of(&self.build).unwrap_or_else(|error| {
            told.fails(&error);
            None
        });
        let now = self.clock.now();
        let takes = rows
            .iter()
            .filter_map(|one| one.task.row_takes.get(one.row.id()));
        let first = takes.map(|take| Timestamp::from(take.at)).min();
        let helped = Helped::of(tasks.iter().map(Arc::as_ref), first.unwrap_or(now));
        let places = self.line.all_waits(now);
        let used = self.staff.read(|_, roster| {
            let rests = Rests {
                roster,
                helped: &helped,
                runs: &self.runs,
                places: &places,
            };
            let used = |one: &OpenRow| {
                one.time(times.as_ref()?, waits.rows(&one.task.id), rests, now)
            };
            rows.iter().map(used).collect()
        })?;
        Ok(used)
    }

    /// How far the rows that `ask` names are, each with its time where `timed`.
    fn told(&self, ask: &Ask, timed: bool) -> Result<Stages, Refusal> {
        let kept = self.standings.told();
        let (tasks, hold) = self
            .staff
            .read(|index, roster| (index.shared(), roster.hold.clone()))?;
        let asked = tasks.iter().filter(|task| {
            task.open() && ask.task.as_ref().is_none_or(|id| task.id == id.as_str())
        });
        let asked: Vec<&Arc<Task>> = asked.collect();
        let ids: Vec<TaskId> = tasks
            .iter()
            .filter(|task| task.open())
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = self.room.of(&ids)?;
        let unread = |error: StoreError| Refusal::new(format!("stages.read: {error}"));
        let waits = Waits::of(&tasks, |id| self.store.plan(id), &questions);
        let waits = waits.map_err(unread)?;

        let mut rows = Vec::new();
        let (mut open, mut merged) = (BTreeSet::new(), BTreeSet::new());
        let mut steps: BTreeMap<&str, RowSteps> = BTreeMap::new();
        let mut told = Told::default();
        let at = kept.at();
        if at.is_none() {
            told.failed = Some("GitHub is still being read".to_owned());
        }
        for task in asked {
            match RowSteps::among(&*self.store, task, &tasks) {
                Ok(read) => drop(steps.insert(&task.id, read)),
                Err(error) => told.fails(&error),
            }
            for row in waits.rows(&task.id).iter().filter(|row| row.open()) {
                let requests: Vec<&PullRequestRef> = task.links_of(row.id()).collect();
                let (done, going): (Vec<_>, Vec<_>) =
                    requests.iter().partition(|pr| task.merged(**pr));
                merged.extend(done.into_iter().cloned());
                open.extend(going.into_iter().cloned());
                rows.push(OpenRow {
                    task,
                    row,
                    requests,
                });
            }
        }
        let waiting = self.line.waiting();
        let resting = Resting::of(&waiting, &tasks, &waits, hold.as_ref());
        self.open(&open, &kept, &waiting, &mut told)?;
        self.merged(&merged, &mut told);

        let used = match timed {
            true => self.used(&rows, &tasks, &waits, &mut told)?,
            false => vec![None; rows.len()],
        };

        let designs_first = self.settings.now().limits.designs_first;
        let (mut rows_told, mut left_out) = (BTreeMap::new(), BTreeSet::new());
        for (one, used) in rows.into_iter().zip(used) {
            let OpenRow {
                task,
                row,
                requests: prs,
            } = &one;
            let Ok(id) = task.id.parse() else { continue };
            let key = Subtask {
                task: id,
                row: row.id().to_owned(),
            };
            let known = |pr: &&PullRequestRef| match told.stands.get(*pr) {
                Some(stands) => Ok(RowRequest {
                    pr: (*pr).clone(),
                    stands: match one.is_taken_in(pr) {
                        true => stands.clone().taken_in(),
                        false => stands.clone(),
                    },
                }),
                None if kept.of(pr).is_some() => {
                    Err(format!("GitHub tells nothing of the checks of {pr}"))
                }
                None => Err(format!("{pr} is not read yet")),
            };
            let requests = match prs.iter().map(known).collect::<Result<Vec<_>, String>>()
            {
                Ok(requests) => requests,
                Err(why) => {
                    told.failed.get_or_insert(why);
                    left_out.insert(key);
                    continue;
                }
            };
            let steps = steps
                .get(task.id.as_str())
                .and_then(|steps| steps.of_row(row.id()));
            // Its builder is done with a row that somebody looks at, whatever steps are open.
            let to_do = steps.filter(|_| task.open_look(row.id()).is_none());
            let state = waits.state(&task.id, row);
            let mut stood = Stood::of(&state, &requests, to_do, task.moved(row, prs));
            // Its requests all merged, and a look saw that they do not do: it is as before its first one.
            if task.is_unmended(row.id(), prs.iter().copied()) {
                stood.next = Next::of(&state, &[], to_do);
            }
            let designed_first = designs_first && row.is_designed_first();
            if designed_first && matches!(stood.next, Next::Begin(_)) {
                stood.next = Next::Begin(LargeRow { task, row }.design());
            }
            if stood.next == Next::Write && resting.holds(task, row) {
                stood.next = Next::Place;
            }
            if hold.as_ref().is_some_and(|hold| hold.stops(task, row)) {
                stood.next = Next::stopped(stood.next);
            }
            let mut standing = Standing::of(&stood, &requests, steps, used);
            standing = standing.with_helps(tasks.iter().map(Arc::as_ref));
            standing.late = task.late_answer(row.id()).and_then(|note| {
                Some(LateAnswer {
                    part: note.told.late.as_ref()?.part,
                    text: note.told.text.one_line(),
                    at: note.at,
                })
            });
            rows_told.insert(key, standing.with_look(task, row.id()));
        }
        Ok(Stages {
            before: self.last.keep(ask.task.as_ref(), &rows_told, &left_out),
            rows: rows_told,
            failed: told.failed,
            at: at.map(At::from),
        })
    }
}
