//! `co route` and `co step`: the route a task takes from triage, and its steps along that route to done, by hand or
//! as its own events and its PRs' states on GitHub decide them.

use std::collections::{BTreeSet, HashMap};
use std::str::FromStr;

use co_core::{
    Body, LearnedOwed, MANAGER, Plan, PrSettled, PrState, QuestionId, Refusal, RouteName, Routed, StepTaken, TEAM_LEAD,
    TaskId,
};
use co_store::roster::{FOLDER, Roster};
use co_store::store::{Write, Writer};
use co_store::task::{NoCarry, Step, Task, TaskFile, Tasks};

use crate::company::{Company, CompanyError};

/// The closing note of a task stopped before its work was done: its close asks nobody what they learned.
pub const STOPPED: &str = "stopped:";

/// The steps of a direct route: triage straight to execution.
const DIRECT: [Step; 6] = [
    Step::Intake,
    Step::Triage,
    Step::Execution,
    Step::Knowledge,
    Step::Learning,
    Step::Done,
];

/// The steps of a task with no route yet.
const UNROUTED: [Step; 2] = [Step::Intake, Step::Triage];

/// The state of each of a task's linked PRs on GitHub, by link. A PR without one settles nothing and holds its task's
/// merge step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen(HashMap<String, PrState>);

impl Seen {
    /// GitHub's word on some of `task`'s linked PRs, by the task's spelling of each link, over the settles the task
    /// records for the others, so a task whose last PR settles moves on although GitHub was read for that one alone.
    pub fn reported<'a>(task: &Task, states: impl IntoIterator<Item = (&'a str, PrState)>) -> Seen {
        let recorded = task
            .settled
            .iter()
            .map(|(url, settled)| (url.clone(), settled.body.state));
        let read = states.into_iter().map(|(url, state)| (url.to_owned(), state));
        Seen(recorded.chain(read).collect())
    }

    /// The PR's state, when GitHub gave one.
    fn state(&self, url: &str) -> Option<PrState> {
        self.0.get(url).copied()
    }

    /// Whether the PR is merged or closed on GitHub.
    fn settles(&self, url: &str) -> bool {
        matches!(self.state(url), Some(PrState::Merged | PrState::Closed))
    }
}

/// The steps a task walks.
pub trait Walks {
    /// Its route's steps in order: every step for discovery, triage straight to execution for direct, and intake to
    /// triage with no route yet.
    fn walk(&self) -> &'static [Step];

    /// The step after the one it is at; none at the end of its walk.
    fn ahead(&self) -> Option<Step>;
}

impl Walks for Task {
    fn walk(&self) -> &'static [Step] {
        match self.route.as_ref().map(|route| route.name) {
            None => &UNROUTED,
            Some(RouteName::Direct) => &DIRECT,
            Some(RouteName::Discovery) => &Step::ALL,
        }
    }

    fn ahead(&self) -> Option<Step> {
        let walk = self.walk();
        let here = walk.iter().position(|step| *step == self.step())?;
        walk.get(here + 1).copied()
    }
}

impl Company<'_> {
    /// Writes the task's route from the triage questions answered yes, for its manager: at triage, or in place of
    /// the `auto:` route co wrote for a PR linked before triage, until learning, so the route's agreements still
    /// reach the merge.
    pub fn route(&mut self, task_id: &str, yes: &BTreeSet<String>) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER])?;
            let here = task.step();
            let replaces_auto =
                task.route_note.starts_with(StepTaken::AUTO) && matches!(here, Step::Execution | Step::Knowledge);
            if here != Step::Triage && !replaces_auto {
                let auto = StepTaken::AUTO;
                return Err(Refusal::new(format!(
                    "{task_id} is at {here}; the route is written at triage (co step {task_id} triage), or replaces \
                     co's own `{auto}` route before learning."
                ))
                .into());
            }
            let route = self.config.routing.route(yes)?;
            let routed = Routed {
                route: route.name,
                answers: route.answers,
                agree: route.agree,
                note: String::new(),
            };
            self.append(write, task_id, routed.into(), None)
        })
    }

    /// Moves the task one step along its route; closing it is the manager's. The manager closes a stopped or finished
    /// task from any step with a note starting `stopped:` or `finished:`; any other note keeps the route's order. Every
    /// close needs its blockers resolved and its questions ended, and one that is not `stopped:` records who has not
    /// said yet what they learned (`learned-owed`), whose queues then hold the task until each does. A note that holds a
    /// credential is refused.
    pub fn step(&mut self, task_id: &str, step: Step, note: &str) -> Result<Task, CompanyError> {
        let roles: &[&str] = match step {
            Step::Done => &[MANAGER],
            _ => &[MANAGER, TEAM_LEAD],
        };
        let store = self.store;
        // Asked before the write, so this waits for the daemon outside the store's lock.
        let questions = match step {
            Step::Done => self.open_questions(task_id)?,
            _ => Vec::new(),
        };
        store.write(|write| {
            let mut task = write.load(task_id)?;
            self.member(&task, roles)?;
            self.clean(note)?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is at done; the next step is none, not {step}.")).into());
            }
            let closing_early =
                step == Step::Done && (note.starts_with(STOPPED) || note.starts_with(StepTaken::FINISHED));
            let ahead = task.ahead();
            if !closing_early && ahead != Some(step) {
                if task.route.is_none() && task.step() == Step::Triage {
                    return Err(
                        Refusal::new(format!("{task_id} has no route yet: co route {task_id} --yes <keys>.")).into(),
                    );
                }
                let ahead = ahead.map_or("none", Step::name);
                return Err(Refusal::new(format!(
                    "{task_id} is at {}; the next step is {ahead}, not {step}.",
                    task.step()
                ))
                .into());
            }
            if step == Step::Execution {
                let pending = task.route_pending();
                if !pending.is_empty() {
                    let groups: Vec<String> = pending.iter().map(|group| group.join(" or ")).collect();
                    return Err(Refusal::new(format!(
                        "the route needs agreement from {}: co verdict {task_id} route approve",
                        groups.join("; ")
                    ))
                    .into());
                }
            }
            if step == Step::Done {
                let blockers: Vec<&str> = task.open_blockers().iter().map(|b| b.id.as_str()).collect();
                if !blockers.is_empty() {
                    return Err(Refusal::new(format!("open blockers: {}", blockers.join(", "))).into());
                }
                if !questions.is_empty() {
                    let open: Vec<String> = questions.iter().map(QuestionId::to_string).collect();
                    return Err(Refusal::new(format!("open questions: {}", open.join(", "))).into());
                }
                let roster: Roster = write.read_log(FOLDER)?.parse()?;
                let members = match note.starts_with(STOPPED) {
                    true => Vec::new(),
                    false => self.unanswered(&task, &roster)?,
                };
                if !members.is_empty() {
                    self.append(write, task_id, LearnedOwed { members }.into(), None)?;
                }
            }
            task = self.append(
                write,
                task_id,
                StepTaken {
                    step: step.name().to_owned(),
                    note: note.to_owned(),
                }
                .into(),
                None,
            )?;
            self.print_decisions(write, task_id)?;
            Ok(task)
        })
    }

    fn open_questions(&self, task_id: &str) -> Result<Vec<QuestionId>, Refusal> {
        let task = task_id
            .parse()
            .map_err(|e: <TaskId as FromStr>::Err| Refusal::new(e.to_string()))?;
        self.questions.open(&task)
    }

    /// Whether the task has no open question; one nobody can tell of keeps it open.
    fn asks_nothing(&self, task_id: &str) -> bool {
        match self.open_questions(task_id) {
            Ok(open) => open.is_empty(),
            Err(error) => {
                tracing::warn!(%error, %task_id, "the task stays open");
                false
            }
        }
    }

    /// Takes, as this session, each step the task's events already decided, with an `auto:` note; with `seen`, each
    /// linked PR merged or closed on GitHub is recorded settled, and a settled one open again reopened
    /// (`decided`). Any session may take these steps; a manager's `co step` still moves the task.
    pub fn advance(&self, task_id: &str, seen: &Seen) -> Result<Task, CompanyError> {
        self.store.write(|write| self.advanced(write, task_id, seen))
    }

    /// `advance` inside `write`, so a command's own writes and the steps they decide land in one commit.
    pub(crate) fn advanced(&self, write: &mut Write<'_>, task_id: &str, seen: &Seen) -> Result<Task, CompanyError> {
        // An advance writes no verdict, so the status each step leaves asks the carry about no PR.
        let writer = Writer {
            session: &self.session,
            routing: &self.config.routing,
            carry: &mut NoCarry,
        };
        let was_open = write.load(task_id)?.open();
        let task = write.advance(task_id, |write, task| self.decided(write, task, seen), writer)?;
        if task.open() != was_open {
            self.print_decisions(write, task_id)?;
        }
        Ok(task)
    }

    /// The next event the task's own events call for, or none. A linked PR moves intake and triage to execution, on the
    /// direct route when none was written, once the route's agreements are in; a PR linked at knowledge or learning
    /// moves the task back to execution. Every linked PR merged or closed, one of them merged, with no row of
    /// `plan.md` open, moves execution through knowledge, whose updates the merged PRs carry, to learning; at learning,
    /// with no open blocker and no open question, the task records who has not said yet what they learned
    /// and closes. A standing task stays at execution.
    fn decided(&self, write: &Write<'_>, task: &Task, seen: &Seen) -> Result<Option<Body>, CompanyError> {
        let prs: Vec<&str> = task.prs.keys().map(String::as_str).collect();
        for url in &prs {
            let held = task.settled.contains_key(*url);
            if let Some(state) = seen.state(url)
                && held == (state == PrState::Open)
            {
                let settled = PrSettled {
                    url: (*url).to_owned(),
                    state,
                };
                return Ok(Some(settled.into()));
            }
        }
        let taken = |step: Step, why: &str| {
            let step = StepTaken {
                step: step.name().to_owned(),
                note: format!("{} {why}", StepTaken::AUTO),
            };
            Some(Body::from(step))
        };
        let linked = format!("{} linked", prs.join(", "));
        let merged: Vec<&str> = prs
            .iter()
            .copied()
            .filter(|url| seen.state(url) == Some(PrState::Merged))
            .collect();
        let late = task.linked_since_step();
        let step = task.step();
        Ok(match step {
            Step::Intake if !prs.is_empty() => taken(Step::Triage, &linked),
            Step::Triage if !prs.is_empty() && task.route.is_none() => {
                let route = self.config.routing.route(&BTreeSet::new())?;
                let routed = Routed {
                    route: route.name,
                    answers: route.answers,
                    agree: route.agree,
                    note: format!("{} {linked}", StepTaken::AUTO),
                };
                Some(routed.into())
            }
            Step::Triage
                if !prs.is_empty()
                    && task.route.as_ref().is_some_and(|route| route.name == RouteName::Direct)
                    && task.route_pending().is_empty() =>
            {
                taken(Step::Execution, &linked)
            }
            Step::Knowledge | Step::Learning if !late.is_empty() => {
                taken(Step::Execution, &format!("{} linked", late.join(", ")))
            }
            Step::Execution | Step::Knowledge | Step::Learning if task.standing => None,
            Step::Execution | Step::Knowledge
                if !merged.is_empty()
                    && prs.iter().all(|url| seen.settles(url))
                    && Plan::from(write.text(&task.id, TaskFile::Plan)?.as_str())
                        .open_rows()
                        .is_empty() =>
            {
                let next = if step == Step::Execution {
                    Step::Knowledge
                } else {
                    Step::Learning
                };
                taken(next, &format!("{} merged", merged.join(", ")))
            }
            // The one wait for the daemon under the store's lock: only here is it known that the task would close.
            Step::Learning if task.open_blockers().is_empty() && self.asks_nothing(&task.id) => {
                let roster: Roster = write.read_log(FOLDER)?.parse()?;
                let members = self.unanswered(task, &roster)?;
                match task.learned_owed.is_none() && !members.is_empty() {
                    true => Some(LearnedOwed { members }.into()),
                    false => taken(Step::Done, "the work is done"),
                }
            }
            _ => None,
        })
    }
}
