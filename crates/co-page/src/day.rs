//! `page.day`: what happened in the company's tasks since a moment, or in one of them since it was opened.

use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{
    Assigned, At, Blocker, Body, Created, Decision, Event, Line, MemberName, Moved, Orbit, PageScreen, PrLinked,
    PrSettled, PrState, PullRequestRef, Refusal, Repo, Resolved, Screens, StepTaken, Taken, TaskId, Verdict,
};
use co_messages::members::{KeptStaff, Members};
use co_store::roster::Directory;
use co_store::task::Task;
use serde::{Deserialize, Serialize};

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
        let Members { directory, .. } = self.staff.members()?;
        let reader = Reader {
            screen: self.screens.screen()?,
            directory,
        };
        self.staff.read(|index, _| {
            let asked = |id: &str| ask.task.as_ref().is_none_or(|task| task.as_str() == id);
            let tasks: Vec<Logged> = index
                .tasks()
                .filter(|task| asked(&task.id))
                .filter_map(Logged::of)
                .collect();
            let mut events: Vec<(&Logged, &Event)> = tasks
                .iter()
                .flat_map(|logged| logged.events.iter().map(move |event| (logged, event)))
                .filter(|(_, event)| ask.since.is_none_or(|since| event.at >= since))
                .collect();
            events.sort_by_key(|(_, event)| event.at);
            let (events, next) = reader.shown(&events);
            let broken = index.broken().keys();
            Day {
                events,
                next,
                unread: broken
                    .filter(|id| asked(id) && !reader.screen.names([id.as_str()], &[]))
                    .count(),
            }
        })
    }
}

/// A task's log, with what every event of it is judged by.
struct Logged<'t> {
    task: TaskId,
    /// The task's repositories: a bare `#7` in its texts is a pull request of one of them.
    repos: Vec<Repo>,
    events: &'t [Event],
}

impl<'t> Logged<'t> {
    fn of(task: &'t Task) -> Option<Logged<'t>> {
        Some(Logged {
            task: task.id.parse().ok()?,
            repos: task.repos.iter().filter_map(|repo| repo.parse().ok()).collect(),
            events: &task.events,
        })
    }
}

/// Reads events as the page shows them.
struct Reader {
    screen: Arc<PageScreen>,
    directory: Arc<Directory>,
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
        let Logged { task, repos, .. } = logged;
        let (did, texts) = self.did(&event.body, repos)?;
        let by = self.member(&event.session);
        let to = match &did {
            Did::Assigned { to } => to.as_ref(),
            _ => None,
        };
        let members = by.iter().chain(to).map(MemberName::as_str);
        if self
            .screen
            .names([task.as_str()].into_iter().chain(texts).chain(members), repos)
        {
            return None;
        }
        Some(Happened {
            at: event.at,
            task: task.clone(),
            by,
            did,
        })
    }

    /// What `body`, of a task in `repos`, says was done, with every text it holds. Each kind names all its fields, so a
    /// new one does not build before somebody says whether it holds a text.
    fn did<'e>(&self, body: &'e Body, repos: &[Repo]) -> Option<(Did, Vec<&'e str>)> {
        Some(match body {
            Body::Created(Created { title, repos: named }) => {
                let texts = named.iter().map(String::as_str).chain([title.as_str()]);
                (Did::Created, texts.collect())
            }
            Body::Assigned(Assigned {
                role: _,
                member,
                name,
                repo,
                reviews: _,
            }) => {
                let to = self.member(member).or_else(|| name.parse().ok());
                (
                    Did::Assigned { to },
                    repo.as_deref().into_iter().chain([name.as_str()]).collect(),
                )
            }
            Body::PrLinked(PrLinked { url, author: _ }) => (Did::Linked { pr: url.parse().ok()? }, vec![url.as_str()]),
            Body::PrSettled(PrSettled { url, state }) => {
                let pr = url.parse().ok()?;
                (Did::Settled { pr, state: *state }, vec![url.as_str()])
            }
            Body::Verdict(verdict) => {
                let Verdict {
                    subject,
                    decision,
                    note,
                    checks,
                    findings,
                    sha: _,
                    role: _,
                    required: _,
                    name: _,
                    base_sha: _,
                    read: _,
                    since_base: _,
                    since: _,
                    since_bytes: _,
                } = verdict;
                let did = Did::Judged {
                    pr: subject.parse().ok(),
                    decision: *decision,
                };
                let found = findings.iter().flat_map(|tags| [&tags.place, &tags.rule, &tags.text]);
                let texts = [subject, note].into_iter().chain(checks).chain(found);
                (did, texts.map(String::as_str).collect())
            }
            Body::Taken(Taken {
                role: _,
                member: _,
                name: _,
                row,
                repos: named,
            }) => {
                let texts = [row].into_iter().chain(named).map(String::as_str).collect();
                (
                    Did::Taken {
                        row: self.line(row, repos),
                    },
                    texts,
                )
            }
            Body::StepTaken(StepTaken { step, note }) => (
                Did::Stepped {
                    step: self.line(step, repos),
                },
                vec![step.as_str(), note.as_str()],
            ),
            Body::Moved(Moved { to }) => (Did::Moved { to: *to }, Vec::new()),
            Body::Blocker(blocker) => {
                let Blocker {
                    id,
                    what,
                    to,
                    options,
                    recommend,
                    details,
                    role: _,
                } = blocker;
                let texts = [id, what, to, recommend].into_iter().chain(options).map(String::as_str);
                let details = details.iter().flat_map(|details| details.texts());
                (
                    Did::Blocked {
                        to: self.line(to, repos),
                    },
                    texts.chain(details).collect(),
                )
            }
            Body::Resolved(Resolved { blocker, decision }) => {
                (Did::Resolved, vec![blocker.as_str(), decision.as_str()])
            }
            Body::Unassigned(_)
            | Body::Joined(_)
            | Body::Routed(_)
            | Body::LearnedOwed(_)
            | Body::Learned(_)
            | Body::PrOutside(_)
            | Body::PrHeld(_)
            | Body::PrTagged(_)
            | Body::PrUntagged(_)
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
            | Body::ActGranted(_)
            | Body::LastRows(_) => return None,
        })
    }

    /// The name `session` has on the staff, or had when it left.
    fn member(&self, session: &str) -> Option<MemberName> {
        let Directory { names, former, .. } = &*self.directory;
        names.get(session).or_else(|| former.get(session))?.parse().ok()
    }

    /// `text` as the page shows it.
    fn line(&self, text: &str, repos: &[Repo]) -> Option<Line> {
        Line::of(text, &self.screen, repos).ok()
    }
}
