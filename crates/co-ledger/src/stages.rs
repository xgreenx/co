//! `stages.read`: how far each open row of the plans is, and what comes next for it, as the daemon tells it.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    At,
    PrHelped,
    PullRequestRef,
    TaskId,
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
        Task,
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

impl Shown<'_> {
    /// Its stage alone: `in review`, `as last known: in review` or `live, last look by rel-1`.
    pub fn stage(&self) -> String {
        let looker = self.standing.looker.as_ref();
        let by = looker.map_or(String::new(), |name| format!(" by {name}"));
        format!("{}{}{by}", self.mark(), self.standing.stage)
    }

    fn mark(&self) -> &'static str {
        if self.last_known {
            "as last known: "
        } else {
            ""
        }
    }
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.mark(), self.standing)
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
    /// How many of its requests merged.
    pub merged: usize,
    /// Its requests that are open or merged, the open ones first.
    pub requests: Vec<PullRequestRef>,
    /// Those of them that are drafts.
    #[serde(default)]
    pub drafts: Vec<PullRequestRef>,
    /// What members did for its requests beside a review, in the order told.
    #[serde(default)]
    pub helps: Vec<PrHelped>,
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
        let writes = stood.next.writes(requests, steps);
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
        let helps = tasks.flat_map(|task| &task.helps);
        let own = helps.filter(|help| self.requests.contains(&help.body.url));
        self.helps = own.map(|help| help.body.clone()).collect();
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

impl fmt::Display for Standing {
    /// `in review, 3 of 5 steps done, 40 min of 55 min used: 25 min of work, 10 min for reviews, 5 min in queues; 15 min left: waits for the approval of an architect; 1 of 2 requests merged; last change 2026-12-24T09:30:00+00:00; <links>`.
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
        for help in &self.helps {
            write!(f, "; helped by {help}")?;
        }
        if let Some(moved) = &self.moved {
            write!(f, "; last change {moved}")?;
        }
        if all > 0 {
            let links: Vec<String> =
                self.requests.iter().map(ToString::to_string).collect();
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

/// The time a row has and what it used of it, from its take to its last merge. It reads as `40 min of 55 min used: 25 min
/// of work, 10 min for reviews, 5 min in queues; 15 min left`, and goes on with `; merged 30 min ago` for one whose
/// requests all merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeUsed {
    /// The time that it has together with the rows taken with it.
    pub given: Minutes,
    /// What it used.
    pub used: Minutes,
    /// What it went to; none in the answer of an older daemon.
    #[serde(default)]
    pub parts: Option<TimeParts>,
}

/// What the time a row used went to, and the wait after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeParts {
    /// Its member's own part: until the request is ready, and each mend after a review.
    pub work: Minutes,
    /// The wait for the reviews.
    pub reviews: Minutes,
    /// The wait for a run's turn and for the merge.
    pub queue: Minutes,
    /// Since its last merge, for one whose requests all merged: the wait for a version and a look, which is none of its
    /// time.
    pub since_merge: Option<Minutes>,
}

impl TimeParts {
    /// What the time on `clock` went to, merged `since_merge` ago.
    pub fn of(clock: &Clock, since_merge: Option<Minutes>) -> TimeParts {
        TimeParts {
            work: clock.work.into(),
            reviews: clock.reviews.into(),
            queue: clock.queue.into(),
            since_merge,
        }
    }

    /// The name of the part that took the most of the time used.
    pub fn longest(&self) -> &'static str {
        let parts = [
            (self.work, "work"),
            (self.reviews, "reviews"),
            (self.queue, "queues"),
        ];
        let longest = parts.iter().max_by_key(|(minutes, _)| *minutes);
        longest.map_or("work", |(_, name)| name)
    }
}

impl fmt::Display for TimeUsed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TimeUsed { given, used, parts } = self;
        write!(f, "{used} of {given} used")?;
        if let Some(TimeParts {
            work,
            reviews,
            queue,
            ..
        }) = parts
        {
            write!(
                f,
                ": {work} of work, {reviews} for reviews, {queue} in queues;"
            )?;
        } else {
            f.write_str(",")?;
        }
        match given.0.checked_sub(used.0) {
            Some(left) => write!(f, " {} left", Minutes(left))?,
            None => write!(f, " {} over", Minutes(used.0.abs_diff(given.0)))?,
        }
        match parts.and_then(|parts| parts.since_merge) {
            Some(since) => write!(f, "; merged {since} ago"),
            None => Ok(()),
        }
    }
}
