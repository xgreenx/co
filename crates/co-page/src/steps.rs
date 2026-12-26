//! `page.steps`: the steps of the flow that one task went through, each with its time.

use crate::OneTask;
use std::{
    slice,
    sync::Arc,
};

use co_core::{
    At,
    Refusal,
    company::OWNER_WORD,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::members::KeptStaff;
use co_shown::Screens;
use co_store::{
    raised::{
        Stands,
        TaskQuestions,
        TellsQuestions,
    },
    task::{
        Step,
        Stepped,
        Task,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::{
    Links as _,
    Reader,
};

/// `page.steps`: a task's steps.
pub struct StepsRoute;

impl Route for StepsRoute {
    const NAME: &'static str = "page.steps";
    type Ask = OneTask;
    type Answer = Walked;
    const WRITES: bool = false;
}

/// The steps of a task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Walked {
    /// Those it went through, the first one first. One it went back to stands here again. The last one goes on unless
    /// the task is done.
    pub steps: Vec<Walk>,
    /// The steps its route has after the one it stands at, in order; no further than the triage until it has a route,
    /// and none once it is done.
    pub ahead: Vec<Step>,
}

/// One stay at a step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Walk {
    /// The step.
    pub step: Step,
    /// From when to when.
    #[serde(flatten)]
    pub time: Span,
    /// When, within that time, a blocker logged for the owner was open; no two of them overlap. A question put to the
    /// owner in another way is not here.
    pub logged_waits: Vec<Span>,
}

/// A stretch of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Span {
    /// When it began.
    pub started: At,
    /// When it ended; none while it goes on.
    pub ended: Option<At>,
}

impl Span {
    /// The part of it that lies in `other`; none where they share no time.
    fn within(self, other: Span) -> Option<Span> {
        let started = self.started.max(other.started);
        let ended = self.ended.into_iter().chain(other.ended).min();
        let some = ended.is_none_or(|ended| started < ended);
        some.then_some(Span { started, ended })
    }
}

/// The `page.steps` route's handler.
pub struct TaskSteps {
    /// The tasks.
    pub staff: Arc<KeptStaff>,
    /// The questions asked in them.
    pub questions: Arc<dyn TellsQuestions + Send + Sync>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for TaskSteps {
    type Route = StepsRoute;
    type Error = Refusal;

    /// The steps. A task the page never shows is refused in the words of one that does not exist.
    fn serve(&self, OneTask { task }: OneTask) -> Result<Walked, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let questions = self.questions.of(slice::from_ref(&task))?;
        let known = self.staff.read(|index, _| {
            let known = index.task(&task)?;
            let walking = Walking {
                task: known,
                questions: &questions,
            };
            let walked = Walked {
                steps: walking.walks(),
                ahead: walking.ahead(),
            };
            Some((known.title.clone(), known.repos(), walked))
        })?;
        let (title, repos, walked) = known
            .map_or_else(Default::default, |(title, repos, walked)| {
                (Some(title), repos, walked)
            });
        reader.may_show(StepsRoute::NAME, &task, title.as_deref(), &repos)?;
        Ok(walked)
    }
}

/// A task on its route, with the questions asked in it.
struct Walking<'a> {
    task: &'a Task,
    questions: &'a TaskQuestions,
}

impl Walking<'_> {
    /// Each stay of the task at a step. A step logged again with another note goes on.
    fn walks(&self) -> Vec<Walk> {
        let waits = self.waits();
        let mut stays: Vec<&Stepped> = self.task.steps.iter().collect();
        stays.dedup_by_key(|stay| stay.step);
        let ends = stays.iter().skip(1).map(|next| Some(next.at)).chain([None]);
        let taken = stays
            .iter()
            .zip(ends)
            .filter(|(stay, _)| stay.step != Step::Done);
        taken
            .map(|(stay, ended)| {
                let time = Span {
                    started: stay.at,
                    ended,
                };
                Walk {
                    step: stay.step,
                    time,
                    logged_waits: waits
                        .iter()
                        .filter_map(|wait| wait.within(time))
                        .collect(),
                }
            })
            .collect()
    }

    /// The steps that the task has before it.
    fn ahead(&self) -> Vec<Step> {
        let after = self
            .task
            .walk()
            .iter()
            .copied()
            .filter(|step| *step > self.task.step());
        after.filter(|step| *step != Step::Done).collect()
    }

    /// When a blocker or a blocking question of the task for the owner was open, in order; those that overlap are one.
    fn waits(&self) -> Vec<Span> {
        let raised = self.questions.raised(self.task).into_iter();
        let owners = raised.filter(|raised| raised.blocks && raised.to == OWNER_WORD);
        let mut open: Vec<Span> = owners
            .map(|raised| Span {
                started: raised.since,
                ended: match raised.stands {
                    Stands::Open { .. } => None,
                    Stands::Ended(at) => Some(at),
                },
            })
            .collect();
        open.sort_unstable();
        let mut waits: Vec<Span> = Vec::new();
        for next in open {
            match waits.last_mut() {
                Some(last) if last.ended.is_none_or(|ended| next.started <= ended) => {
                    last.ended = last
                        .ended
                        .zip(next.ended)
                        .map(|(last, next)| last.max(next));
                }
                _ => waits.push(next),
            }
        }
        waits
    }
}
