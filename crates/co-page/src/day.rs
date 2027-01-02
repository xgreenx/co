//! `page.day`: what happened in the company's tasks since a moment, or in one of them since it was opened.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    Assigned,
    At,
    Body,
    Created,
    Decision,
    Event,
    MemberName,
    Moved,
    Orbit,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Resolved,
    RowMoved,
    StepTaken,
    Taken,
    TaskId,
    Verdict,
    daemon::{
        Route,
        Serves,
    },
};
use co_messages::members::KeptStaff;
use co_shown::{
    Line,
    Screens,
};
use co_store::task::Task;
use serde::{
    Deserialize,
    Serialize,
};

use crate::reader::{
    Links as _,
    Reader,
};

/// `page.day`: the tasks' events, oldest first.
pub struct DayRoute;

impl DayRoute {
    /// How many events one answer holds before it ends, at the next moment that has one.
    pub const MOST: usize = 2_000;
}

impl Route for DayRoute {
    const NAME: &'static str = "page.day";
    type Ask = Ask;
    type Answer = Day;
    const WRITES: bool = false;
}

/// Which events are asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The task whose events; every task's without one.
    pub task: Option<TaskId>,
    /// The moment from which on, its own events included; from the first event without one.
    pub since: Option<At>,
}

/// The events asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// They, oldest first.
    pub events: Vec<Happened>,
    /// The title of each task they name, an ended one too; a title the page may not show is missing.
    pub titles: BTreeMap<TaskId, Line>,
    /// The `since` of the ask that goes on where this answer ends; none when it holds the last event.
    pub next: Option<At>,
    /// How many of the tasks have a log that cannot be read, whose events are missing here.
    pub unread: usize,
}

/// One event of a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Happened {
    /// When.
    pub at: At,
    /// In which task.
    pub task: TaskId,
    /// The member who did it; none for a session with no name on the staff.
    pub by: Option<MemberName>,
    /// What, its kind and fields beside the ones above.
    #[serde(flatten)]
    pub did: Did,
}

/// What a member did in a task. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Did {
    /// Opened the task.
    Created,
    /// Gave a member a role in it.
    Assigned {
        /// The member.
        to: Option<MemberName>,
    },
    /// Linked a pull request to it.
    Linked {
        /// The pull request.
        pr: PullRequestRef,
    },
    /// Recorded a pull request as merged, closed or open again.
    Settled {
        /// The pull request.
        pr: PullRequestRef,
        /// What it is now.
        state: PrState,
    },
    /// Gave a verdict.
    Judged {
        /// The pull request; none for a verdict on the task's route, a release or a push.
        pr: Option<PullRequestRef>,
        /// The verdict.
        decision: Decision,
    },
    /// Took a row of its plan.
    Taken {
        /// The row's id.
        row: Option<Line>,
    },
    /// Took the task to a step.
    Stepped {
        /// The step's name.
        step: Option<Line>,
    },
    /// Placed the task on an orbit.
    Moved {
        /// The orbit.
        to: Orbit,
    },
    /// Placed a row of its plan on an orbit.
    RowMoved {
        /// The row's id.
        row: Option<Line>,
        /// The orbit; none where it stands as the plan has it again.
        to: Option<Orbit>,
    },
    /// Raised a blocker.
    Blocked {
        /// The role that is to decide, or the owner.
        to: Option<Line>,
    },
    /// Resolved a blocker.
    Resolved,
}

/// The `page.day` route's handler.
pub struct Days {
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
}

impl Serves for Days {
    type Route = DayRoute;
    type Error = Refusal;

    /// The events of the ask. A task the list holds answers as one that does not exist.
    fn serve(&self, ask: Ask) -> Result<Day, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        self.staff.read(|index, _| {
            let asked =
                |id: &str| ask.task.as_ref().is_none_or(|task| task.as_str() == id);
            let tasks: Vec<Logged> = index
                .tasks()
                .filter(|task| asked(&task.id))
                .filter_map(Logged::of)
                .collect();
            let mut events: Vec<(&Logged, &Event)> = tasks
                .iter()
                .flat_map(|logged| {
                    let events = logged.task.events.iter();
                    events.map(move |event| (logged, &**event))
                })
                .filter(|(_, event)| ask.since.is_none_or(|since| event.at >= since))
                .collect();
            events.sort_by_key(|(_, event)| event.at);
            let (events, next) = reader.shown(&events);
            let told: BTreeSet<&TaskId> =
                events.iter().map(|event| &event.task).collect();
            let titles = tasks
                .iter()
                .filter(|logged| told.contains(&logged.id))
                .filter_map(|logged| {
                    Some((
                        logged.id.clone(),
                        reader.line(&logged.task.title, &logged.repos)?,
                    ))
                })
                .collect();
            Day {
                events,
                titles,
                next,
                unread: reader.unread(index).filter(|id| asked(id)).count(),
            }
        })
    }
}

/// A task's log, with what every event of it is judged by.
struct Logged<'t> {
    id: TaskId,
    repos: Vec<Repo>,
    task: &'t Task,
}

impl<'t> Logged<'t> {
    fn of(task: &'t Task) -> Option<Logged<'t>> {
        Some(Logged {
            id: task.id.parse().ok()?,
            repos: task.repos(),
            task,
        })
    }
}

impl Reader {
    /// The first [`DayRoute::MOST`] of `events` the page shows with the rest of their last moment, and the moment the
    /// next answer starts at: were a moment cut in two, the next answer would tell part of it twice.
    fn shown(&self, events: &[(&Logged, &Event)]) -> (Vec<Happened>, Option<At>) {
        let mut shown: Vec<Happened> = Vec::new();
        for (logged, event) in events {
            let full = shown.len() >= DayRoute::MOST;
            if full && shown.last().is_some_and(|last| last.at < event.at) {
                return (shown, Some(event.at));
            }
            shown.extend(self.happened(logged, event));
        }
        (shown, None)
    }

    /// `event` of `logged`; none for a kind the page draws nowhere, and for an event with any field, a verdict's note
    /// too, or a member's name in it that names what the page never shows.
    fn happened(&self, logged: &Logged, event: &Event) -> Option<Happened> {
        let Logged { id, repos, task } = logged;
        // The task that links a request tells of its end; one whose rows went into it does not tell it again.
        if let Body::PrSettled(settled) = &event.body
            && !task
                .prs
                .contains_key(settled.url.of(&**task).first().as_ref())
        {
            return None;
        }
        let (did, texts) = self.did(&event.body, logged)?;
        let by = self.member(&event.session);
        let to = match &did {
            Did::Assigned { to } => to.as_ref(),
            _ => None,
        };
        let members = by.iter().chain(to).map(MemberName::as_str);
        if self.screen.names(
            [id.as_str()]
                .into_iter()
                .chain(texts.iter().map(|text| &**text))
                .chain(members),
            repos,
        ) {
            return None;
        }
        Some(Happened {
            at: event.at,
            task: id.clone(),
            by,
            did,
        })
    }

    /// What `body`, of the task of `logged`, says was done, with every text it holds. Each kind names all its fields, so a
    /// new one does not build before somebody says whether it holds a text.
    fn did<'e>(
        &self,
        body: &'e Body,
        logged: &Logged,
    ) -> Option<(Did, Vec<Cow<'e, str>>)> {
        let Logged { task, repos, .. } = logged;
        Some(match body {
            Body::Created(created) => {
                let Created {
                    title,
                    repos: named,
                    ..
                } = &**created;
                let texts = named.iter().map(String::as_str).chain([title.as_str()]);
                (Did::Created, texts.map(Cow::from).collect())
            }
            Body::Assigned(assigned) => {
                let Assigned {
                    role: _,
                    member,
                    name,
                    repo,
                    reviews: _,
                } = &**assigned;
                let to = self.member(member).or_else(|| name.parse().ok());
                (
                    Did::Assigned { to },
                    repo.as_deref()
                        .into_iter()
                        .chain([name.as_str()])
                        .map(Cow::from)
                        .collect(),
                )
            }
            body @ (Body::PrLinked(_) | Body::ChangeShown(_)) => {
                let pr = task.links(body)?;
                let text = Cow::Owned(pr.to_string());
                (Did::Linked { pr: pr.clone() }, vec![text])
            }
            Body::PrSettled(settled) => {
                let PrSettled { url, state } = &**settled;
                let (pr, state) = (url.of(&**task).link()?, *state);
                let text = Cow::Owned(pr.to_string());
                let pr = pr.clone();
                (Did::Settled { pr, state }, vec![text])
            }
            Body::Verdict(verdict) => {
                let Verdict {
                    subject,
                    decision,
                    note,
                    checks,
                    findings,
                    back,
                    sha: _,
                    role: _,
                    required: _,
                    name: _,
                    base_sha: _,
                    read: _,
                    since_base: _,
                    since: _,
                    since_bytes: _,
                    unled: _,
                    beside: _,
                    lifts: _,
                    judged: _,
                    answered: _,
                    act: _,
                    taken: _,
                    rounds: _,
                    from_summary: _,
                } = &**verdict;
                let pr = subject.of(&**task).link();
                let did = Did::Judged {
                    pr: pr.cloned(),
                    decision: *decision,
                };
                let found = findings
                    .iter()
                    .flat_map(|tags| [&tags.place, &tags.rule, &tags.text]);
                let texts = [note].into_iter().chain(checks).chain(found).chain(back);
                let subject = pr.map_or_else(
                    || subject.of(&**task).first().to_string(),
                    ToString::to_string,
                );
                let subject = Cow::Owned(subject);
                (
                    did,
                    texts.map(|text| text.into()).chain([subject]).collect(),
                )
            }
            Body::Taken(taken) => {
                let Taken {
                    role: _,
                    member: _,
                    name: _,
                    row,
                    repos: named,
                    word: _,
                    leaves: _,
                    said: _,
                } = &**taken;
                let texts = [row].into_iter().chain(named).map(Cow::from).collect();
                (
                    Did::Taken {
                        row: self.line(row, repos),
                    },
                    texts,
                )
            }
            Body::StepTaken(taken) => {
                let StepTaken { step, note } = &**taken;
                let did = Did::Stepped {
                    step: self.line(step, repos),
                };
                (did, vec![step.into(), note.into()])
            }
            Body::Moved(moved) => {
                let Moved { to, word: _ } = &**moved;
                (Did::Moved { to: *to }, Vec::new())
            }
            Body::RowMoved(moved) => {
                let RowMoved { row, to, word: _ } = &**moved;
                let did = Did::RowMoved {
                    row: self.line(row, repos),
                    to: *to,
                };
                (did, vec![row.into()])
            }
            Body::Blocker(blocker) => (
                Did::Blocked {
                    to: self.line(&blocker.to, repos),
                },
                blocker.texts().map(Cow::from).collect(),
            ),
            Body::Resolved(resolved) => {
                let Resolved { blocker, decision } = &**resolved;
                (Did::Resolved, vec![blocker.into(), decision.into()])
            }
            Body::Unassigned(_)
            | Body::Paused(_)
            | Body::Resumed(_)
            | Body::Unplaced(_)
            | Body::RowCancelled(_)
            | Body::RowOpened(_)
            | Body::LookOpened(_)
            | Body::LookLater(_)
            | Body::WentBack(_)
            | Body::Summed(_)
            | Body::ActionSummed(_)
            | Body::LookTaken(_)
            | Body::LookGiven(_)
            | Body::LookWaits(_)
            | Body::LookEnded(_)
            | Body::Leftover(_)
            | Body::ShapeAsked(_)
            | Body::ShapeSettled(_)
            | Body::PointAnswered(_)
            | Body::Titled(_)
            | Body::MergesWithoutOwner(_)
            | Body::Released(_)
            | Body::KeptBack(_)
            | Body::Needed(_)
            | Body::Chatted(_)
            | Body::Told(_)
            | Body::Joined(_)
            | Body::Routed(_)
            | Body::LearnedOwed(_)
            | Body::Learned(_)
            | Body::PrOutside(_)
            | Body::PrCoworkers(_)
            | Body::ReviewOwed(_)
            | Body::ReviewEnded(_)
            | Body::OwedEnded(_)
            | Body::ReplyBegun(_)
            | Body::ReplyUndone(_)
            | Body::WordAnswered(_)
            | Body::PrRow(_)
            | Body::PrRowLeft(_)
            | Body::PrJoined(_)
            | Body::PrWentInto(_)
            | Body::PrHolds(_)
            | Body::PrMends(_)
            | Body::PrDecided(_)
            | Body::PrHandedUp(_)
            | Body::PushLetGo(_)
            | Body::PushCounts(_)
            | Body::PrLook(_)
            | Body::PrHelped(_)
            | Body::ChangeOpened(_)
            | Body::RowsDesigned(_)
            | Body::Published(_)
            | Body::RunOver(_)
            | Body::PrHeld(_)
            | Body::PrTagged(_)
            | Body::PrUntagged(_)
            | Body::LintsPassed(_)
            | Body::VersionTried(_)
            | Body::Message(_)
            | Body::Pinned(_)
            | Body::Standing(_)
            | Body::ReposAdded(_)
            | Body::ReposRemoved(_)
            | Body::Granted(_)
            | Body::Dispatched(_)
            | Body::Merged(_)
            | Body::RunGranted(_)
            | Body::Ran(_)
            | Body::WindowGranted(_)
            | Body::DispatchStarted(_)
            | Body::Deployed(_)
            | Body::ActGranted(_)
            | Body::Finished(_)
            | Body::ReviewsJudged(_)
            | Body::Left(_)
            | Body::LastRows(_)
            | Body::PieceNamed(_)
            | Body::PlanSplit(_)
            | Body::NewsNamed(_)
            | Body::FeatureSaid(_) => return None,
        })
    }
}
