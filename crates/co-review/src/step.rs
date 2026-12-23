//! `co route` and `co step`: the route a task takes from triage, and its steps along that route to done, by hand or
//! as its own events and its PRs' states on GitHub decide them.

use std::collections::{BTreeSet, HashMap};

use co_core::{
    Body, LessonsOwed, MANAGER, Plan, PrOutside, PrSettled, Refusal, RouteName, Routed, StepTaken, TEAM_LEAD,
};
use co_github::PrState;
use co_ledger::lessons::{Lesson, Table};
use co_store::roster::{FOLDER, Roster};
use co_store::store::{Write, Writer};
use co_store::task::{NoCarry, Step, Task, TaskFile, Tasks};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};

/// The closing note of a task stopped before its work was done: closing writes `none` for each member who owes a
/// lessons row and wrote none, so the close leaves nobody owing.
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

/// A linked PR's states on GitHub that settle it: no one's turn after either.
const SETTLED: [&str; 2] = ["merged", "closed"];

/// What GitHub says of a task's linked PRs, by link: each one's state, `open`, `merged` or `closed`, and the login of
/// each one's opener outside the company. A PR it gives no state settles nothing and holds its task's merge step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Each PR's state.
    pub states: HashMap<String, String>,
    /// The login of each PR's opener outside the company.
    pub openers: HashMap<String, String>,
}

impl Seen {
    /// GitHub's word on some of `task`'s linked PRs, by the task's spelling of each link, over the settles the task
    /// records for the others, so a task whose last PR settles moves on although GitHub was read for that one alone.
    pub fn reported<'a>(task: &Task, states: impl IntoIterator<Item = (&'a str, PrState)>) -> Seen {
        let recorded = task
            .settled
            .iter()
            .map(|(url, settled)| (url.clone(), settled.body.state.clone()));
        let read = states
            .into_iter()
            .map(|(url, state)| (url.to_owned(), state.to_string()));
        Seen {
            states: recorded.chain(read).collect(),
            openers: HashMap::new(),
        }
    }

    /// The PR's state, when GitHub gave one.
    fn state(&self, url: &str) -> Option<&str> {
        self.states.get(url).map(String::as_str)
    }

    /// Whether the PR is merged or closed on GitHub.
    fn settles(&self, url: &str) -> bool {
        self.state(url).is_some_and(|state| SETTLED.contains(&state))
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
    /// task from any step with a note starting `stopped:` or `finished:`; any other note keeps the route's order. A
    /// `stopped:` close writes `none` for each member who owes a lessons row and wrote none. Every close needs its
    /// blockers resolved and no credential in its lessons, and records who still owes a row (`lessons-owed`), whose
    /// queues then hold the task until each writes it.
    pub fn step(&mut self, task_id: &str, step: Step, note: &str) -> Result<Task, CompanyError> {
        let roles: &[&str] = match step {
            Step::Done => &[MANAGER],
            _ => &[MANAGER, TEAM_LEAD],
        };
        let store = self.store;
        store.write(|write| {
            let mut task = write.load(task_id)?;
            self.member(&task, roles)?;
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
                let pending = task.turns(self.carry.as_mut()).route_pending();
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
                let roster: Roster = write.read_log(FOLDER)?.parse()?;
                if note.starts_with(STOPPED) {
                    let exempt: Vec<&str> = roster.owe_none(&task, self.build)?.into_iter().collect();
                    let table = Table::from(write.text(task_id, TaskFile::Lessons)?.as_str());
                    let today = Timestamp::now().to_zoned(TimeZone::UTC).date();
                    let rows = table
                        .owing(&task, &exempt)
                        .iter()
                        .map(|owing| {
                            let name = if owing.name.is_empty() { MANAGER } else { owing.name };
                            Lesson::of_line(owing.role, name, "none", today).map(|lesson| format!("{lesson}\n"))
                        })
                        .collect::<Result<String, _>>()?;
                    if !rows.is_empty() {
                        write.note(task_id, TaskFile::Lessons, &rows, "lessons")?;
                    }
                }
                let text = write.text(task_id, TaskFile::Lessons)?;
                if let Some(why) = self.credential(&task, &text) {
                    return Err(Refusal::new(why).into());
                }
                let members = self.owing(&task, &text, &roster)?;
                if !members.is_empty() {
                    self.append(write, task_id, LessonsOwed { members }.into(), None)?;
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

    /// Takes, as this session, each step the task's events already decided, with an `auto:` note; with `seen`, each
    /// linked PR merged or closed on GitHub is recorded settled, a settled one open again reopened, and an outside
    /// opener recorded (`decided`). Any session may take these steps; a manager's `co step` still moves the task.
    pub fn advance(&self, task_id: &str, seen: &Seen) -> Result<Task, CompanyError> {
        self.store.write(|write| self.advanced(write, task_id, seen))
    }

    /// `advance` inside `write`, so a command's own writes and the steps they decide land in one commit.
    pub(crate) fn advanced(&self, write: &mut Write<'_>, task_id: &str, seen: &Seen) -> Result<Task, CompanyError> {
        // An advance writes no verdict, so the status each step leaves asks the carry about no PR (T1's rule).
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
    /// with no open blocker and no credential in its lessons, the task records who still owes a lessons row and
    /// closes. A standing task stays at execution.
    fn decided(&self, write: &Write<'_>, task: &Task, seen: &Seen) -> Result<Option<Body>, CompanyError> {
        let prs: Vec<&str> = task.prs.keys().map(String::as_str).collect();
        for url in &prs {
            let settled = task.settled.contains_key(*url) || seen.settles(url);
            if let Some(author) = seen.openers.get(*url)
                && !author.is_empty()
                && !settled
                && !task.outside.contains_key(*url)
            {
                let outside = PrOutside {
                    url: (*url).to_owned(),
                    author: author.clone(),
                };
                return Ok(Some(outside.into()));
            }
        }
        for url in &prs {
            let held = task.settled.contains_key(*url);
            if let Some(state) = seen.state(url)
                && (seen.settles(url) && !held || state == "open" && held)
            {
                let settled = PrSettled {
                    url: (*url).to_owned(),
                    state: state.to_owned(),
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
            .filter(|url| seen.state(url) == Some("merged"))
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
            // The route's agreements are verdicts on no PR, so they ask the carry nothing.
            Step::Triage
                if !prs.is_empty()
                    && task.route.as_ref().is_some_and(|route| route.name == RouteName::Direct)
                    && task.turns(&mut NoCarry).route_pending().is_empty() =>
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
            Step::Learning if task.open_blockers().is_empty() => {
                let text = write.text(&task.id, TaskFile::Lessons)?;
                if self.credential(task, &text).is_some() {
                    return Ok(None);
                }
                let roster: Roster = write.read_log(FOLDER)?.parse()?;
                let members = self.owing(task, &text, &roster)?;
                match task.lessons_owed.is_none() && !members.is_empty() {
                    true => Some(LessonsOwed { members }.into()),
                    false => taken(Step::Done, "the work is done"),
                }
            }
            _ => None,
        })
    }
}
