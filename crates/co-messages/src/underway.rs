//! The deployments that go on, as the daemon read them last: held in memory alone, until each ends.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use co_core::{At, Conclusion, MemberName, RunRef, TaskId};
use co_github::{JobAttempt, RunStatus};

use crate::messages::room::{Part, Room};

/// A deployment that goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// Its run.
    pub run: RunRef,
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
}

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

impl From<JobAttempt> for Step {
    fn from(job: JobAttempt) -> Step {
        let stands = match (job.conclusion, &job.status) {
            (Some(how), _) => StepStands::Ended(how),
            (None, RunStatus::Open(status)) if status == "in_progress" => StepStands::Goes,
            (None, RunStatus::Open(status)) if status == "waiting" => StepStands::Waits,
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
        let ours = kept.values().flatten().filter(|one| one.tasks.contains(task.as_str()));
        let mut ours: Vec<Running> = ours.cloned().collect();
        ours.sort_by(|a, b| b.started.cmp(&a.started));
        ours
    }

    /// Whether a step of one goes on or waits for its turn, so that the next read may find another state. One that only
    /// waits for a person moves when GitHub tells of it.
    pub fn moves(&self) -> bool {
        let kept = self.kept();
        let mut steps = kept.values().flatten().filter(|one| !one.tasks.is_empty());
        steps.any(|one| !one.steps.iter().any(|step| step.stands == StepStands::Waits) || one.goes())
    }

    fn kept(&self) -> MutexGuard<'_, BTreeMap<String, Vec<Running>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Running {
    /// Whether one of its steps goes on.
    pub fn goes(&self) -> bool {
        self.steps.iter().any(|step| step.stands == StepStands::Goes)
    }

    /// The step that waits for a person, while no other goes on.
    pub fn waits(&self) -> Option<&Step> {
        let waiting = self.steps.iter().find(|step| step.stands == StepStands::Waits);
        waiting.filter(|_| !self.goes())
    }
}
