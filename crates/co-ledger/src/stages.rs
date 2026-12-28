//! `stages.read`: how far each open row of the plans is, and what comes next for it, as the daemon tells it.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    At,
    ChangeName,
    HelpGiven,
    PullRequestRef,
    Stored,
    TaskId,
    TimePart,
    daemon::Route,
};
use co_store::{
    OwnerWords,
    Requested,
    RowRequest,
    Stage,
    Stood,
    order::Subtask,
    steps::Steps,
    task::{
        Clock,
        Goes,
        Task,
        Turned,
        Work,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::gripes::Minutes;

/// From how many minutes on an answer says how old it is: without an event the daemon looks at GitHub each five.
const OLD: i64 = 6;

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
    /// How far each row left out was when it was last told, before the daemon started too: for a reader who looks, and
    /// nothing is decided by it.
    #[serde(default)]
    pub before: BTreeMap<Subtask, Standing>,
    /// Why some are left out.
    pub failed: Option<String>,
    /// When GitHub was last looked at for them; none before the daemon's first look.
    pub at: Option<At>,
}

/// How far a row is, for a reader who looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown<'s> {
    /// Where it stands.
    pub standing: &'s Standing,
    /// Whether it stood there when it was last told, and nobody told of it since.
    pub last_known: bool,
}

/// How far a row is, as it reads at a moment: its time counted to then.
#[derive(Clone, Copy, Debug)]
pub struct ShownAt<'s> {
    shown: Shown<'s>,
    now: Timestamp,
}

impl<'s> Shown<'s> {
    /// Its stage alone: `in review`, `as last known: in review` or `live, last look by rel-1`.
    pub fn stage(&self) -> String {
        let looker = self.standing.looker.as_ref();
        let by = looker.map_or(String::new(), |name| format!(" by {name}"));
        format!("{}{}{by}", self.mark(), self.standing.stage)
    }

    /// How it reads at `now`.
    pub fn at(self, now: Timestamp) -> ShownAt<'s> {
        ShownAt { shown: self, now }
    }

    fn mark(&self) -> &'static str {
        if self.last_known {
            "as last known: "
        } else {
            ""
        }
    }
}

impl fmt::Display for ShownAt<'_> {
    /// `in review, 3 of 5 steps done, 40 min of 55 min used: 25 min of work, 10 min for reviews, 5 min in queues; 15 min left: waits for the approval of an architect; 1 of 2 requests merged; last change 2026-12-24T09:30:00+00:00; <links>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ShownAt { shown, now } = *self;
        let standing = shown.standing;
        write!(f, "{}{}", shown.mark(), standing.stage)?;
        if let Some(StepsDone { done, all }) = standing.steps {
            write!(f, ", {done} of {all} steps done")?;
        }
        if let Some(time) = &standing.time {
            write!(f, ", {}", time.at(now))?;
        }
        if let Some(late) = &standing.late {
            write!(f, ", {late}")?;
        }
        write!(f, ": {}", standing.next)?;
        let all = standing.requests.len();
        if standing.merged > 0 && standing.merged < all {
            write!(f, "; {} of {all} requests merged", standing.merged)?;
        }
        for help in &standing.helps {
            write!(f, "; helped by {help}")?;
        }
        if let Some(moved) = &standing.moved {
            write!(f, "; last change {moved}")?;
        }
        if all > 0 {
            let links: Vec<String> =
                standing.requests.iter().map(ToString::to_string).collect();
            write!(f, "; {}", links.join(" "))?;
        }
        Ok(())
    }
}

/// Where a row stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// How far it is.
    pub stage: Stage,
    /// Whether its member has something to write for it now; none in the answer of an older daemon.
    #[serde(default)]
    pub writes: Option<bool>,
    /// How many of its steps are done; none for a row without steps.
    pub steps: Option<StepsDone>,
    /// Its time, and what it used of it; none for one that nobody took or whose points give no time.
    pub time: Option<TimeUsed>,
    /// What comes next, and who does it.
    pub next: String,
    /// The session name of who has its last look; none in the answer of an older daemon.
    #[serde(default)]
    pub looker: Option<String>,
    /// What the owner reads of it; none in the answer of an older daemon.
    #[serde(default)]
    pub for_owner: Option<OwnerWords>,
    /// The newest answer in its talk to why its time ran out; none while there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<LateAnswer>,
    /// How many of its requests merged.
    pub merged: usize,
    /// Its requests that are open or merged, the open ones first.
    pub requests: Vec<PullRequestRef>,
    /// Those of them that are drafts.
    #[serde(default)]
    pub drafts: Vec<PullRequestRef>,
    /// What members did for its requests beside a review, in the order told.
    #[serde(default)]
    pub helps: Vec<HelpGiven>,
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
    /// That of a row that stands as `stood`, with its `requests`, its `steps` and its `time`.
    pub fn of(
        stood: &Stood,
        requests: &[RowRequest],
        steps: Option<&Steps>,
        time: Option<TimeUsed>,
    ) -> Standing {
        let writes = stood.writes(requests, steps);
        let mut requests: Vec<&RowRequest> = requests.iter().collect();
        requests.sort_by_key(|one| matches!(one.stands, Requested::Merged(_)));
        let drafts = requests.iter().filter(|one| {
            matches!(
                one.stands,
                Requested::Draft | Requested::InLine | Requested::TakenIn { draft: true }
            )
        });
        Standing {
            stage: stood.next.stage(),
            writes: Some(writes),
            steps: steps.map(StepsDone::from),
            time,
            next: stood.next.to_string(),
            looker: None,
            for_owner: Some(stood.next.for_owner()),
            late: None,
            merged: stood.merged,
            drafts: drafts.map(|one| one.pr.clone()).collect(),
            requests: requests.into_iter().map(|one| one.pr.clone()).collect(),
            helps: Vec::new(),
            moved: stood.moved,
        }
    }

    /// This, with what the logs of `tasks` tell of the helps for its requests.
    #[must_use]
    pub fn with_helps<'t>(mut self, tasks: impl Iterator<Item = &'t Task>) -> Standing {
        let own = tasks.flat_map(|task| {
            let requests = &self.requests;
            let is_own = |url: &Stored<ChangeName>| {
                let first = url.of(task).first();
                requests.iter().any(|pr| task.is_one(pr, first.as_ref()))
            };
            task.helps.iter().filter(move |help| is_own(&help.body.url))
        });
        self.helps = own.map(|help| help.body.help.clone()).collect();
        self
    }

    /// This, with what the last look at `row` of `task` came to so far.
    #[must_use]
    pub fn with_look(mut self, task: &Task, row: &str) -> Standing {
        let Some(tells) = task.look_tells(row) else {
            return self;
        };
        let look = task.open_look(row);
        self.next = match look {
            Some(_) => tells,
            None => format!("{tells}; {}", self.next),
        };
        self.looker = look.and_then(|look| Some(look.holder.as_ref()?.name.clone()));
        self
    }
}

/// How many rows are at each stage, for an epic's own line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted(BTreeMap<Stage, usize>);

impl Stages {
    /// How old they are at `now`, in words; none before [`OLD`].
    pub fn old(&self, now: Timestamp) -> Option<String> {
        let minutes = now.duration_since(self.at?.into()).as_mins();
        (minutes >= OLD).then(|| format!("as GitHub stood {minutes} min ago"))
    }

    /// How far `row` is, as last known where nobody told of it since; none where nobody ever did.
    pub fn shown(&self, row: &Subtask) -> Option<Shown<'_>> {
        let told = self.rows.get(row).map(|standing| (standing, false));
        let (standing, last_known) =
            told.or_else(|| Some((self.before.get(row)?, true)))?;
        Some(Shown {
            standing,
            last_known,
        })
    }

    /// Every row of which anybody ever told, as [`Stages::shown`] gives it.
    pub fn all_shown(&self) -> impl Iterator<Item = (&Subtask, Shown<'_>)> {
        let of = |last_known| {
            move |(row, standing)| {
                (
                    row,
                    Shown {
                        standing,
                        last_known,
                    },
                )
            }
        };
        self.rows
            .iter()
            .map(of(false))
            .chain(self.before.iter().map(of(true)))
    }

    /// The rows of `task` by their stage, as last known where nobody told of one since.
    pub fn counted(&self, task: &TaskId) -> Counted {
        let mut counted = BTreeMap::new();
        for (_, row) in self.all_shown().filter(|(key, _)| key.task == *task) {
            *counted.entry(row.standing.stage).or_default() += 1;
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

/// A member's answer in a row's talk to why its time ran out. It reads as `late for reviews: "<what it says>"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateAnswer {
    /// The part of the time it is about.
    pub part: TimePart,
    /// What it says, on one line.
    pub text: String,
    /// When it was written.
    pub at: At,
}

impl fmt::Display for LateAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "late for {}: {:?}", self.part, self.text)
    }
}

/// The time a row has and what it used of it, from its take to its last merge, as moments: an answer stays the same
/// while nothing turns, and a reader counts the minutes at its own now. At a now it reads as `40 min of 55 min used: 25
/// min of work, 15 min of it writing, 10 min for reviews, 5 min in queues; 15 min left`, and goes on with `; merged 30 min ago` for one whose
/// requests all merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeUsed {
    /// The time that it has together with the rows taken with it.
    pub given: Minutes,
    /// What it went to until `at`.
    pub parts: TimeParts,
    /// When it last turned to another part, or its last merge.
    pub at: At,
    /// The part that grows since `at`; none while nothing does: it is held, let go or merged.
    pub runs: Option<TimePart>,
    /// The part of the work that grows with it; none while the work does not, and in the answer of an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub works: Option<WorkPart>,
    /// When its requests all merged; none before.
    pub merged: Option<At>,
}

/// What the time a row used went to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeParts {
    /// Its member's own part: until the request is ready, and each mend after a review.
    pub work: Minutes,
    /// What that work went to; none in the answer of an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of_work: Option<WorkParts>,
    /// The wait for the reviews.
    pub reviews: Minutes,
    /// The wait for a run's turn and for the merge.
    pub queue: Minutes,
}

/// A part of the work on a row. It reads as what the time went to: `in its own test runs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkPart {
    /// All that no record names anything for.
    Writing,
    /// Its member's own runs, from their turns on.
    Tests,
    /// The wait of the finished change for a place among the open requests.
    Place,
    /// What its member mended after a review.
    Mends,
}

impl fmt::Display for WorkPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WorkPart::Writing => "writing",
            WorkPart::Tests => "in its own test runs",
            WorkPart::Place => "waiting for a place among the open requests",
            WorkPart::Mends => "in mends after a review",
        })
    }
}

/// What the work on a row went to. Together they are the work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkParts {
    /// All but the other three.
    pub writing: Minutes,
    /// Its member's own runs, from their turns on.
    pub tests: Minutes,
    /// The wait of the finished change for a place among the open requests.
    pub place: Minutes,
    /// What its member mended after a review.
    pub mends: Minutes,
}

/// The part that took the most of the work, and how much. It reads as `25 min of it in its own test runs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MostWork {
    /// The part.
    pub part: WorkPart,
    /// What it took.
    pub took: Minutes,
}

impl fmt::Display for MostWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of it {}", self.took, self.part)
    }
}

impl From<&Work> for WorkParts {
    fn from(work: &Work) -> WorkParts {
        let [whole, tests, place, mends] =
            [work.whole(), work.tests, work.place, work.mends].map(Minutes::from);
        // The minutes that rounding leaves over are the writing's, so that together they are the work.
        let writing = whole.0.saturating_sub(tests.0 + place.0 + mends.0);
        WorkParts {
            writing: Minutes(writing),
            tests,
            place,
            mends,
        }
    }
}

impl WorkParts {
    fn part(&mut self, part: WorkPart) -> &mut Minutes {
        match part {
            WorkPart::Writing => &mut self.writing,
            WorkPart::Tests => &mut self.tests,
            WorkPart::Place => &mut self.place,
            WorkPart::Mends => &mut self.mends,
        }
    }

    /// The part that took the most; none of no work.
    fn most(&self) -> Option<MostWork> {
        let parts = [
            (self.mends, WorkPart::Mends),
            (self.place, WorkPart::Place),
            (self.tests, WorkPart::Tests),
            (self.writing, WorkPart::Writing),
        ];
        let most = parts.into_iter().max_by_key(|(minutes, _)| *minutes);
        most.filter(|(took, _)| took.0 > 0)
            .map(|(took, part)| MostWork { part, took })
    }
}

impl TimeParts {
    /// What the time on `clock` went to.
    pub fn of(clock: &Clock) -> TimeParts {
        TimeParts {
            work: clock.work.whole().into(),
            of_work: Some(WorkParts::from(&clock.work)),
            reviews: clock.reviews.into(),
            queue: clock.queue.into(),
        }
    }

    /// The time used.
    pub fn used(&self) -> Minutes {
        Minutes(self.work.0 + self.reviews.0 + self.queue.0)
    }

    /// The part that took the most of the time used.
    pub fn longest(&self) -> TimePart {
        let parts = [
            (self.work, TimePart::Work),
            (self.reviews, TimePart::Reviews),
            (self.queue, TimePart::Queues),
        ];
        let longest = parts.iter().max_by_key(|(minutes, _)| *minutes);
        longest.map_or(TimePart::Work, |(_, part)| *part)
    }

    /// The part that took the most of the work; none where there was none, or an older daemon told of it.
    pub fn most_work(&self) -> Option<MostWork> {
        self.of_work?.most()
    }

    fn part(&mut self, part: TimePart) -> &mut Minutes {
        match part {
            TimePart::Work => &mut self.work,
            TimePart::Reviews => &mut self.reviews,
            TimePart::Queues => &mut self.queue,
        }
    }
}

impl TimeUsed {
    /// The time `given`, as `turned` tells it until `until`: the row's last merge where it has one, else now.
    pub fn of(
        given: Minutes,
        turned: &Turned,
        merged: Option<Timestamp>,
        until: Timestamp,
    ) -> TimeUsed {
        let (parts, at, (runs, works)) = match merged {
            Some(_) => (TimeParts::of(&turned.until(until)), until, (None, None)),
            None => (
                TimeParts::of(&turned.before),
                turned.at,
                TimeUsed::part_of(turned.since),
            ),
        };
        TimeUsed {
            given,
            parts,
            at: at.into(),
            runs,
            works,
            merged: merged.map(At::from),
        }
    }

    /// What it went to until `now`.
    pub fn parts_at(&self, now: Timestamp) -> TimeParts {
        let mut parts = self.parts;
        if let Some(runs) = self.runs {
            let since: Minutes = now.duration_since(self.at.into()).into();
            parts.part(runs).0 += since.0;
            if let (Some(of_work), Some(works)) = (&mut parts.of_work, self.works) {
                of_work.part(works).0 += since.0;
            }
        }
        parts
    }

    /// How it reads at `now`.
    pub fn at(&self, now: Timestamp) -> TimeAt<'_> {
        TimeAt { time: self, now }
    }

    /// The part of a row's time that what it goes to counts to, and the part of its work; none for a wait that counts to
    /// nobody.
    fn part_of(goes: Option<Goes>) -> (Option<TimePart>, Option<WorkPart>) {
        let works = |part| (Some(TimePart::Work), Some(part));
        match goes {
            None => works(WorkPart::Writing),
            Some(Goes::Testing) => works(WorkPart::Tests),
            Some(Goes::InLine) => works(WorkPart::Place),
            Some(Goes::Mending) => works(WorkPart::Mends),
            Some(Goes::InReview) => (Some(TimePart::Reviews), None),
            Some(Goes::InQueue | Goes::ReadyToMerge) => (Some(TimePart::Queues), None),
            Some(Goes::Waiting | Goes::Helping) => (None, None),
        }
    }
}

/// A row's time as it reads at a moment.
#[derive(Clone, Copy, Debug)]
pub struct TimeAt<'t> {
    time: &'t TimeUsed,
    now: Timestamp,
}

impl fmt::Display for TimeAt<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TimeAt { time, now } = *self;
        let parts = time.parts_at(now);
        let (given, used) = (time.given, parts.used());
        let TimeParts {
            work,
            reviews,
            queue,
            ..
        } = parts;
        let most = parts.most_work();
        let most = most.map_or(String::new(), |most| format!(", {most}"));
        write!(
            f,
            "{used} of {given} used: {work} of work{most}, {reviews} for reviews, {queue} in queues;"
        )?;
        match given.0.checked_sub(used.0) {
            Some(left) => write!(f, " {} left", Minutes(left))?,
            None => write!(f, " {} over", Minutes(used.0.abs_diff(given.0)))?,
        }
        match time.merged {
            Some(merged) => {
                let since: Minutes = now.duration_since(merged.into()).into();
                write!(f, "; merged {since} ago")
            }
            None => Ok(()),
        }
    }
}
