//! The deployments that go on, as the daemon read them last: held in memory alone, until each ends.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
    time::Duration,
};

use co_core::{
    At,
    Conclusion,
    MemberName,
    Repo,
    RunRef,
    Sha,
    TaskId,
    Whole as _,
};
use co_github::{
    JobAttempt,
    RunStatus,
};
use jiff::Timestamp;

use crate::messages::room::{
    Part,
    Room,
};

/// A deployment that goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// Its run.
    pub run: RunRef,
    /// The commit it runs on.
    pub head: Sha,
    /// What it deploys, in the owner's words.
    pub name: String,
    /// When its latest attempt started.
    pub started: At,
    /// The member whose command started it; none where nobody's is known.
    pub starter: Option<MemberName>,
    /// The tasks it belongs to.
    pub tasks: BTreeSet<String>,
    /// The jobs of its latest attempt, as GitHub lists them.
    pub steps: Vec<Step>,
    /// What it is expected to take.
    pub usual: Usual,
}

/// The steps of the last runs of a workflow that passed, from which the next one is estimated. GitHub lists a job only
/// once its turn comes, and a job's name may carry what the run deploys, so steps are alike by their place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usual(Vec<Vec<Step>>);

/// One job of a deployment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Its name.
    pub name: String,
    /// How it stands.
    pub stands: StepStands,
    /// When it started; none until it does.
    pub started: Option<At>,
    /// When it ended.
    pub ended: Option<At>,
}

/// How a step stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepStands {
    /// It waits for its turn or for a machine.
    Queued,
    /// It goes on.
    Goes,
    /// It waits for a person's approval.
    Waits,
    /// It ended.
    Ended(Conclusion),
}

impl Step {
    /// How long it took; none for one that did not pass.
    fn took(&self) -> Option<Duration> {
        let passed = self.stands == StepStands::Ended(Conclusion::Success);
        passed.then_some(self.started?.until(self.ended?))
    }
}

/// A moment that another follows.
trait Before {
    /// How long it is until `to`; nothing where `to` is earlier.
    fn until(self, to: At) -> Duration;
}

impl Before for At {
    fn until(self, to: At) -> Duration {
        let (from, to) = (Timestamp::from(self), Timestamp::from(to));
        to.duration_since(from).try_into().unwrap_or_default()
    }
}

/// The time in which at least one of some steps went on: neither a queue nor a wait for a person is in it.
struct Worked {
    /// What lies behind.
    took: Duration,
    /// From when on a step that has not ended adds to it; none where each ended.
    since: Option<At>,
}

impl Worked {
    fn of(steps: &[Step]) -> Worked {
        let mut spans: Vec<(At, Option<At>)> = steps
            .iter()
            .filter_map(|step| Some((step.started?, step.ended)))
            .collect();
        spans.sort_by_key(|(from, _)| *from);
        let mut worked = Worked {
            took: Duration::ZERO,
            since: None,
        };
        let mut reached: Option<At> = None;
        for (from, to) in spans {
            let Some(to) = to else {
                worked.since = Some(reached.map_or(from, |reached| reached.max(from)));
                break;
            };
            let new = reached.map_or(from, |reached| reached.max(from));
            worked.took += new.until(to);
            reached = Some(reached.map_or(to, |reached| reached.max(to)));
        }
        worked
    }
}

impl Usual {
    /// How many runs an estimate needs.
    pub const LEAST: usize = 3;
    /// How many it is made from, the newest.
    pub const MOST: usize = 5;

    /// From the steps of `runs`, each of which passed; empty from fewer than [`Usual::LEAST`].
    pub fn of(runs: Vec<Vec<Step>>) -> Usual {
        match runs.len() < Usual::LEAST {
            true => Usual::default(),
            false => Usual(runs),
        }
    }

    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How long the step at `place` takes.
    fn step(&self, place: usize) -> Option<Duration> {
        middle(self.0.iter().filter_map(|steps| steps.get(place)?.took()))
    }

    /// How long a run works.
    fn whole(&self) -> Option<Duration> {
        middle(self.0.iter().map(|steps| Worked::of(steps).took))
    }

    /// How many steps a run has.
    fn steps(&self) -> Option<usize> {
        middle(self.0.iter().map(Vec::len))
    }
}

/// The middle one of `all`; none of fewer than [`Usual::LEAST`].
fn middle<T: Ord + Copy>(all: impl Iterator<Item = T>) -> Option<T> {
    let mut all: Vec<T> = all.collect();
    all.sort_unstable();
    all.get(all.len() / 2)
        .copied()
        .filter(|_| all.len() >= Usual::LEAST)
}

impl From<JobAttempt> for Step {
    fn from(job: JobAttempt) -> Step {
        let stands = match (job.conclusion, &job.status) {
            (Some(how), _) => StepStands::Ended(how),
            (None, RunStatus::InProgress) => StepStands::Goes,
            (None, RunStatus::Waiting) => StepStands::Waits,
            (None, _) => StepStands::Queued,
        };
        Step {
            name: job.name,
            // GitHub gives a job that waits the moment it was queued as its start.
            started: job
                .started
                .filter(|_| matches!(stands, StepStands::Goes | StepStands::Ended(_))),
            ended: job.ended,
            stands,
        }
    }
}

/// The deployments that go on, by the workflow they are runs of.
pub struct Underway {
    room: Arc<Room>,
    kept: Mutex<BTreeMap<String, Vec<Running>>>,
}

impl Underway {
    /// None yet; a change of them moves [`Part::Deploys`] of `room`.
    pub fn of(room: Arc<Room>) -> Underway {
        Underway {
            room,
            kept: Mutex::default(),
        }
    }

    /// Those of `workflow` are `running` now.
    pub fn replace(&self, workflow: &str, running: Vec<Running>) {
        let mut kept = self.kept();
        let before = kept.get(workflow).map_or(&[][..], Vec::as_slice);
        if before == running {
            return;
        }
        kept.insert(workflow.to_owned(), running);
        drop(kept);
        self.room.moved(Part::Deploys);
    }

    /// Those of `workflow`.
    pub fn of_workflow(&self, workflow: &str) -> Vec<Running> {
        self.kept().get(workflow).cloned().unwrap_or_default()
    }

    /// Those that belong to `task`, the one that started last first.
    pub fn of_task(&self, task: &TaskId) -> Vec<Running> {
        let kept = self.kept();
        let ours = kept
            .values()
            .flatten()
            .filter(|one| one.tasks.contains(task.as_str()));
        let mut ours: Vec<Running> = ours.cloned().collect();
        ours.sort_by_key(|one| Reverse(one.started));
        ours
    }

    /// Whether a step of one may start before GitHub tells of it.
    pub fn starts_unseen(&self) -> bool {
        self.kept()
            .values()
            .flatten()
            .any(|one| !one.tasks.is_empty() && one.starts_unseen())
    }

    /// Whether one that belongs to a task runs on `head` of `repo`.
    pub fn runs_on(&self, repo: &Repo, head: &Sha) -> bool {
        let kept = self.kept();
        let mut ours = kept.values().flatten().filter(|one| !one.tasks.is_empty());
        ours.any(|one| one.run.repo == *repo && one.head == *head)
    }

    fn kept(&self) -> MutexGuard<'_, BTreeMap<String, Vec<Running>>> {
        self.kept.lock().whole()
    }
}

impl Running {
    /// Whether one of its steps goes on.
    pub fn goes(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.stands == StepStands::Goes)
    }

    /// Whether a step waits for a machine, or none goes on and none waits for a person: GitHub tells of a job once it is
    /// queued and once it ends, never as it starts.
    fn starts_unseen(&self) -> bool {
        let queued = self
            .steps
            .iter()
            .any(|step| step.stands == StepStands::Queued);
        queued || !self.goes() && self.waits().is_none()
    }

    /// The step that waits for a person, while no other goes on.
    pub fn waits(&self) -> Option<&Step> {
        let waiting = self
            .steps
            .iter()
            .find(|step| step.stands == StepStands::Waits);
        waiting.filter(|_| !self.goes())
    }

    /// When the step at `place`, which goes on, is expected to end.
    pub fn step_ends(&self, place: usize) -> Option<At> {
        let step = self
            .steps
            .get(place)
            .filter(|step| step.stands == StepStands::Goes)?;
        Some(step.started? + self.usual.step(place)?)
    }

    /// When the whole is expected to end, never before a step of it; none while a step waits for a person or none goes
    /// on.
    pub fn ends(&self) -> Option<At> {
        if self
            .steps
            .iter()
            .any(|step| step.stands == StepStands::Waits)
        {
            return None;
        }
        let worked = Worked::of(&self.steps);
        let whole = worked.since? + self.usual.whole()?.saturating_sub(worked.took);
        let steps = (0..self.steps.len()).filter_map(|place| self.step_ends(place));
        steps.chain([whole]).max()
    }

    /// How many steps it is expected to have.
    pub fn of(&self) -> Option<usize> {
        self.usual.steps().map(|steps| steps.max(self.steps.len()))
    }
}
