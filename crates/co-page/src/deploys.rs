//! `page.deploys`: the deployments of one task that go on, with their steps, and the last one that ended.

use crate::OneTask;
use std::sync::Arc;

use co_core::{
    At,
    Body,
    Conclusion,
    Deployed,
    Refusal,
    Repo,
    RunRef,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::{
    members::KeptStaff,
    underway::{
        self,
        Running,
        Underway,
    },
};
use co_shown::{
    Line,
    Screens,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::{
    Links as _,
    Reader,
};

/// `page.deploys`: a task's deployments.
pub struct DeploysRoute;

impl Route for DeploysRoute {
    const NAME: &'static str = "page.deploys";
    type Ask = OneTask;
    type Answer = Deploys;
    const WRITES: bool = false;
}

/// The deployments of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deploys {
    /// Those that go on, the one that started last first, then the last one that ended.
    pub deploys: Vec<Deploy>,
}

/// One deployment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deploy {
    /// Its run.
    pub run: RunRef,
    /// What it deploys.
    pub name: Line,
    /// When its latest attempt started.
    pub started: At,
    /// How it stands.
    pub stands: Stands,
    /// When it is expected to end: none while it waits for a person, and none until enough runs like it passed. It may
    /// lie in the past, where this one takes longer.
    pub ends: Option<At>,
    /// How many steps it is expected to have, with those whose turn has not come; none until enough runs passed.
    pub of: Option<usize>,
    /// Its steps so far while it goes on; none once it ended.
    pub steps: Vec<Step>,
}

/// How a deployment stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Stands {
    /// It goes on.
    Goes,
    /// It waits for a person's approval.
    Waits {
        /// The step that waits; none where the page may not show its name.
        step: Option<Line>,
    },
    /// It ended.
    Ended {
        /// How.
        how: Conclusion,
        /// When.
        at: At,
    },
}

/// One step of a deployment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Its name; none where the page may not show it.
    pub name: Option<Line>,
    /// How it stands.
    pub stands: StepStands,
    /// When it started; none until it does.
    pub started: Option<At>,
    /// When it ended.
    pub ended: Option<At>,
    /// When it is expected to end, while it goes on; none until enough runs like it passed.
    pub ends: Option<At>,
}

/// How a step stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepStands {
    /// It waits for its turn or for a machine.
    Queued,
    /// It goes on.
    Goes,
    /// It waits for a person's approval.
    Waits,
    /// It ended.
    Ended {
        /// How.
        how: Conclusion,
    },
}

impl From<underway::StepStands> for StepStands {
    fn from(stands: underway::StepStands) -> StepStands {
        match stands {
            underway::StepStands::Queued => StepStands::Queued,
            underway::StepStands::Goes => StepStands::Goes,
            underway::StepStands::Waits => StepStands::Waits,
            underway::StepStands::Ended(how) => StepStands::Ended { how },
        }
    }
}

/// The `page.deploys` route's handler.
pub struct TaskDeploys {
    /// Those that go on.
    pub underway: Arc<Underway>,
    /// The tasks, whose logs hold how each ended.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for TaskDeploys {
    type Route = DeploysRoute;
    type Error = Refusal;

    /// The deployments. One whose run or name the page may not show is left out, and a task the page never shows is
    /// refused in the words of one that does not exist.
    fn serve(&self, OneTask { task }: OneTask) -> Result<Deploys, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let found = self.staff.read(|index, _| {
            let known = index.task(&task)?;
            let ended = known
                .events
                .iter()
                .rev()
                .find_map(|event| match &event.body {
                    Body::Deployed(deployed) => Some(deployed.clone()),
                    _ => None,
                });
            Some((known.title.clone(), known.repos(), ended))
        })?;
        let (title, repos, ended) = found
            .map_or_else(Default::default, |(title, repos, ended)| {
                (Some(title), repos, ended)
            });
        reader.may_show(DeploysRoute::NAME, &task, title.as_deref(), &repos)?;
        let judge = Judge {
            reader: &reader,
            repos: &repos,
        };
        let running = self.underway.of_task(&task);
        let going = running.iter().filter_map(|running| judge.running(running));
        Ok(Deploys {
            deploys: going
                .chain(ended.and_then(|ended| judge.ended(*ended)))
                .collect(),
        })
    }
}

/// What the page may show of a task's deployments.
struct Judge<'j> {
    reader: &'j Reader,
    repos: &'j [Repo],
}

impl Judge<'_> {
    fn running(&self, running: &Running) -> Option<Deploy> {
        let name = self.name(&running.run, &running.name)?;
        let step = |(place, step): (usize, &underway::Step)| Step {
            name: self.reader.line(&step.name, self.repos),
            stands: step.stands.clone().into(),
            started: step.started,
            ended: step.ended,
            ends: running.step_ends(place),
        };
        Some(Deploy {
            run: running.run.clone(),
            name,
            started: running.started,
            stands: running.waits().map_or(Stands::Goes, |step| Stands::Waits {
                step: self.reader.line(&step.name, self.repos),
            }),
            ends: running.ends(),
            of: running.of(),
            steps: running.steps.iter().enumerate().map(step).collect(),
        })
    }

    fn ended(&self, ended: Deployed) -> Option<Deploy> {
        Some(Deploy {
            name: self.name(&ended.run, &ended.name)?,
            run: ended.run,
            started: ended.started,
            stands: Stands::Ended {
                how: ended.how,
                at: ended.ended,
            },
            ends: None,
            of: None,
            steps: Vec::new(),
        })
    }

    /// The name of a deployment, where the page may show it and the link of its run.
    fn name(&self, run: &RunRef, name: &str) -> Option<Line> {
        let hidden = self
            .reader
            .screen
            .names([run.to_string().as_str()], self.repos);
        self.reader.line(name, self.repos).filter(|_| !hidden)
    }
}
