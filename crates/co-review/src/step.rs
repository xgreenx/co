//! `co route` and `co step`: the route a task takes from triage, and its steps along that route to done, by hand or
//! as its own events and its PRs' states on GitHub decide them.

use std::collections::{
    BTreeSet,
    HashMap,
};

use co_core::{
    Body,
    ChangeName,
    LearnedOwed,
    MANAGER,
    NamesChange,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    ReviewEnded,
    ReviewOwed,
    RouteName,
    Routed,
    Sha,
    StepTaken,
    TEAM_LEAD,
};
use co_store::{
    Plan,
    raised::{
        RaisedId,
        TaskQuestions,
    },
    roster::Roster,
    store::{
        ReadStore,
        Write,
        Writer,
    },
    task::{
        NoCarry,
        Step,
        Task,
        Tasks,
    },
};

use indexmap::IndexSet;

use crate::company::{
    Company,
    CompanyError,
};

/// What the note of a step begins with that co takes because the task's events already decided it.
pub(crate) const AUTO: &str = "auto:";
/// What the closing note of a task begins with whose work merged before its steps caught up.
const FINISHED: &str = "finished:";
/// The closing note of a task stopped before its work was done: its close asks nobody what they learned.
pub const STOPPED: &str = "stopped:";

/// Whether the closing note `note` says more than how the task ends.
pub(crate) fn says_why(note: &str) -> bool {
    let why = [STOPPED, FINISHED]
        .iter()
        .find_map(|how| note.strip_prefix(how));
    !why.unwrap_or(note).trim().is_empty()
}

/// The state of each of a task's linked PRs on GitHub. A PR without one settles nothing and holds its task's
/// merge step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    states: HashMap<ChangeName, PrState>,
    /// The last commit of each, where GitHub told it.
    heads: HashMap<PullRequestRef, Sha>,
}

impl Seen {
    /// GitHub's word on some of `task`'s linked PRs, over the settles the task
    /// records for the others, so a task whose last PR settles moves on although GitHub was read for that one alone.
    pub fn reported<'a>(
        task: &Task,
        states: impl IntoIterator<Item = (&'a PullRequestRef, PrState)>,
    ) -> Seen {
        let recorded = task
            .settled
            .iter()
            .map(|(pr, settled)| (pr.clone(), settled.body.state));
        let read = states.into_iter().map(|(pr, state)| (pr.name(), state));
        Seen {
            states: recorded.chain(read).collect(),
            ..Seen::default()
        }
    }

    /// The same, where `pr` stands at `head`: a coworker's that merged or closed there is reviewed to its end.
    #[must_use]
    pub fn at(mut self, pr: &PullRequestRef, head: &Sha) -> Seen {
        self.heads.insert(pr.clone(), head.clone());
        self
    }

    /// The end of one change of `task`, over what the task records for the others.
    pub(crate) fn named(task: &Task, end: (ChangeName, PrState)) -> Seen {
        let mut seen = Seen::reported(task, []);
        seen.states.extend([end]);
        seen
    }

    /// The PR's state, when GitHub gave one.
    fn state(&self, pr: &ChangeName) -> Option<PrState> {
        self.states.get(pr).copied()
    }

    /// The next line that `task` lacks for `pr`, as GitHub shows it: that it merged, closed or opened again. Before the end of a
    /// coworker's comes that its review goes on, so that no reader finds the one without the other.
    pub(crate) fn lacks(&self, task: &Task, pr: &ChangeName) -> Option<Body> {
        let state = self.state(pr)?;
        if state == task.recorded_state(pr) {
            return None;
        }
        // Without its last commit nobody could tell when its review is over.
        let head = |link: &PullRequestRef| {
            let ends = state != PrState::Open && !task.settled.contains_key(link);
            let goes_on = ends && task.is_coworkers(link) && task.goes_on(link).is_none();
            self.heads.get(link).filter(|_| goes_on).cloned()
        };
        if let Some(link) = pr.pull_request()
            && let Some(head) = head(link)
        {
            let url = link.clone();
            return Some(ReviewOwed { url, head }.into());
        }
        let settled = PrSettled {
            url: pr.clone().into(),
            state,
        };
        Some(settled.into())
    }

    /// Whether the PR is merged or closed on GitHub.
    fn settles(&self, pr: &ChangeName) -> bool {
        matches!(self.state(pr), Some(PrState::Merged | PrState::Closed))
    }
}

/// The steps a task walks.
pub trait Walks {
    /// The step after the one it is at; none at the end of its walk.
    fn ahead(&self) -> Option<Step>;
}

impl Walks for Task {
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
    pub fn route(
        &mut self,
        task_id: &str,
        yes: &BTreeSet<String>,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[MANAGER])?;
            let here = task.step();
            let replaces_auto = task.route_note.starts_with(AUTO) && matches!(here, Step::Execution | Step::Knowledge);
            if here != Step::Triage && !replaces_auto {
                return Err(Refusal::new(format!(
                    "{task_id} is at {here}; the route is written at triage (co step {task_id} triage), or replaces \
                     co's own `{AUTO}` route before learning."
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

    /// Refused where this session may not end `task`, which `co` opened for a review: its team lead and every manager may,
    /// a member of it or not, with a note that says why.
    fn may_end_review(&self, task: &Task, note: &str) -> Result<(), CompanyError> {
        let staff = self.staff()?;
        let own = staff.by_session(&self.session.id);
        if own.is_none_or(|member| member.role != MANAGER) {
            self.member_in(task, &staff, &[MANAGER, TEAM_LEAD])?;
        }
        if !says_why(note) {
            return Err(Refusal::new(format!(
                "{id} ends with a note that says why: co step {id} done --note \"{STOPPED} <why>\".",
                id = task.id
            ))
            .into());
        }
        Ok(())
    }

    /// Moves the task one step along its route; closing it is the manager's, and the team lead's too where `co` opened it
    /// for a review ([`Task::is_opened_for_review`]). They close a stopped or finished task from any step with a note
    /// starting `stopped:` or `finished:`; any other note keeps the route's order. Every close needs its blockers resolved
    /// and its questions ended, and one that is not `stopped:` records who has not said yet what they learned
    /// (`learned-owed`), whose queues then hold the task until each does. A note that holds a credential is refused.
    pub fn step(
        &mut self,
        task_id: &str,
        step: Step,
        note: &str,
    ) -> Result<Task, CompanyError> {
        let roles: &[&str] = match step {
            Step::Done => &[MANAGER],
            _ => &[MANAGER, TEAM_LEAD],
        };
        let store = self.store;
        // Asked before the write, so this waits for the daemon outside the store's lock.
        let questions = match step {
            Step::Done => self.asked(task_id)?,
            _ => TaskQuestions::default(),
        };
        store.write(|write| {
            let mut task = write.load(task_id)?;
            if step == Step::Done && task.is_opened_for_review() {
                self.may_end_review(&task, note)?;
            } else {
                self.member(&task, roles)?;
            }
            self.clean(note)?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is at done; the next step is none, not {step}.")).into());
            }
            let closing_early = step == Step::Done && (note.starts_with(STOPPED) || note.starts_with(FINISHED));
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
                let blockers: Vec<&str> = task.open_blockers().iter().map(|b| b.body.id.as_str()).collect();
                if !blockers.is_empty() {
                    return Err(Refusal::new(format!("open blockers: {}", blockers.join(", "))).into());
                }
                let open: Vec<String> = questions.open(task_id).into_iter().map(RaisedId::to_string).collect();
                if !open.is_empty() {
                    return Err(Refusal::new(format!("open questions: {}", open.join(", "))).into());
                }
                if !note.starts_with(STOPPED)
                    && let Some(left) = self.still_left(write, &task)?
                {
                    return Err(Refusal::new(format!("{task_id} stays open: {left}")).into());
                }
                let roster = Roster::of(write)?;
                let members = match note.starts_with(STOPPED) {
                    true => Vec::new(),
                    false => self.unanswered(&task, &roster, &questions)?,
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
}

/// The findings that merged requests left open, which keep a task open.
#[derive(Debug, thiserror::Error)]
enum StillLeft {
    /// These merged requests left some that no row holds yet, and that nobody would find once the task is closed.
    #[error(
        "the reviews of {} left findings open, and co's daemon has yet to write them into a plan as rows: those for later \
         within a day",
        Self::listed(.0)
    )]
    Unwritten(Vec<ChangeName>),
    /// These rows hold them, and nobody ended the rows.
    #[error(
        "the findings that its merged requests left open are rows of its plan: {}. Close it once they are done, or moved to \
         another task",
        .0.join(", ")
    )]
    Rows(Vec<String>),
}

impl StillLeft {
    /// What keeps `task`, whose plan is `plan`, open; none where nothing does. Where a task of the settings `gathers` what is
    /// for later, those findings that say so themselves are read from a closed task too.
    fn of(task: &Task, plan: &Plan, gathers: bool) -> Option<StillLeft> {
        let later = task.left_for_later(gathers).into_iter().filter(|left| {
            !gathers || left.findings.iter().any(|one| one.tags.mend.is_none())
        });
        let unwritten = task.left_for_now().into_iter().chain(later);
        let unwritten: IndexSet<ChangeName> = unwritten.map(|left| left.change).collect();
        if !unwritten.is_empty() {
            return Some(StillLeft::Unwritten(unwritten.into_iter().collect()));
        }
        // The row of another task is that one's to end.
        let held = task.held_in_rows().filter(|held| held.task.is_none());
        let held = held.map(|held| &held.row);
        let open = held.filter(|id| plan.of_id(id).any(|row| !row.ended()));
        let open: Vec<String> = open.cloned().collect();
        (!open.is_empty()).then_some(StillLeft::Rows(open))
    }

    fn listed(changes: &[ChangeName]) -> String {
        let changes: Vec<String> = changes.iter().map(ChangeName::to_string).collect();
        changes.join(", ")
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The findings of its merged requests that keep `task` open; none where none does.
    fn still_left(
        &self,
        write: &Write<'_>,
        task: &Task,
    ) -> Result<Option<StillLeft>, CompanyError> {
        let gathers = self.build.later_task()?.is_some();
        Ok(StillLeft::of(task, &*write.plan(&task.id)?, gathers))
    }

    /// The questions asked in the task.
    fn asked(&self, task_id: &str) -> Result<TaskQuestions, Refusal> {
        let task = task_id.parse()?;
        self.questions.of(&[task])
    }

    /// The questions asked in the task once none is open; none while one is, or where nobody can tell.
    fn all_ended(&self, task_id: &str) -> Option<TaskQuestions> {
        let asked = self.asked(task_id);
        let asked = asked
            .inspect_err(|error| tracing::warn!(%error, %task_id, "the task stays open"));
        asked.ok().filter(|asked| asked.open(task_id).is_empty())
    }
}

impl Company<'_> {
    /// Ends the review of `task`'s `pr`, a coworker's that merged or closed before, and takes the steps that this decides. Nothing
    /// is written where the task went on since it was read as `task`: whoever looked at it looks again.
    pub fn ends_review(
        &self,
        task: &Task,
        pr: &PullRequestRef,
    ) -> Result<(), CompanyError> {
        let Some(head) = task.goes_on(pr) else {
            return Ok(());
        };
        self.store.write(|write| {
            let now = write.load(&task.id)?;
            if now.events.len() != task.events.len() || now.goes_on(pr) != Some(head) {
                return Ok(());
            }
            let ended = ReviewEnded {
                url: pr.clone(),
                head: head.clone(),
            };
            let writer = Writer {
                session: &self.session,
                routing: &self.config.routing,
                carry: &mut NoCarry,
            };
            write.append(&task.id, ended.into(), writer, None)?;
            self.advanced(write, &task.id, &Seen::reported(&now, []))?;
            Ok(())
        })
    }

    /// Takes, as this session, each step the task's events already decided, with an `auto:` note; with `seen`, each
    /// linked PR merged or closed on GitHub is recorded settled, and a settled one open again reopened
    /// (`decided`). Any session may take these steps; a manager's `co step` still moves the task.
    pub fn advance(&self, task_id: &str, seen: &Seen) -> Result<Task, CompanyError> {
        self.store
            .write(|write| self.advanced(write, task_id, seen))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// `advance` inside `write`, so a command's own writes and the steps they decide land in one commit.
    pub(crate) fn advanced(
        &self,
        write: &mut Write<'_>,
        task_id: &str,
        seen: &Seen,
    ) -> Result<Task, CompanyError> {
        // An advance writes no verdict, so the status each step leaves asks the carry about no PR.
        let writer = Writer {
            session: &self.session,
            routing: &self.config.routing,
            carry: &mut NoCarry,
        };
        let was_open = write.load(task_id)?.open();
        let task = write.advance(
            task_id,
            |write, task| self.decided(write, task, seen),
            writer,
        )?;
        if task.open() != was_open {
            self.print_decisions(write, task_id)?;
        }
        Ok(task)
    }

    /// Whether `task` does nothing but review what coworkers opened.
    fn reviews_alone(
        &self,
        write: &Write<'_>,
        task: &Task,
    ) -> Result<bool, CompanyError> {
        let is_theirs =
            !task.prs.is_empty() && task.prs.keys().all(|pr| task.is_coworkers(pr));
        Ok(is_theirs && write.plan(&task.id)?.rows().is_empty())
    }

    /// The next event the task's own events call for, or none. A linked PR moves intake and triage to execution, on the
    /// direct route when none was written, once the route's agreements are in; a PR linked at knowledge or learning
    /// moves the task back to execution. Every PR it links or joined merged or closed, one of them merged, with no review that goes on and no row of
    /// `plan.md` open, moves execution through knowledge (so does the close of each in a task without a row whose PRs are all coworkers'), whose updates the merged PRs carry, to learning; at learning,
    /// with no open blocker and no open question, the task records who has not said yet what they learned
    /// and closes. A standing task stays at execution.
    fn decided(
        &self,
        write: &Write<'_>,
        task: &Task,
        seen: &Seen,
    ) -> Result<Option<Body>, CompanyError> {
        let prs: Vec<&ChangeName> = task.prs.keys().collect();
        let named = |prs: &[&ChangeName]| {
            let links: Vec<String> = prs.iter().map(ToString::to_string).collect();
            links.join(", ")
        };
        let carrying: Vec<&ChangeName> =
            prs.iter().copied().chain(task.joined()).collect();
        for &url in &carrying {
            if let Some(lacks) = seen.lacks(task, url) {
                return Ok(Some(lacks));
            }
        }
        let taken = |step: Step, why: &str| {
            let step = StepTaken {
                step: step.name().to_owned(),
                note: format!("{AUTO} {why}"),
            };
            Some(Body::from(step))
        };
        let linked = format!("{} linked", named(&prs));
        let merged: Vec<&ChangeName> = carrying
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
                    note: format!("{AUTO} {linked}"),
                };
                Some(routed.into())
            }
            Step::Triage
                if !prs.is_empty()
                    && task
                        .route
                        .as_ref()
                        .is_some_and(|route| route.name == RouteName::Direct)
                    && task.route_pending().is_empty() =>
            {
                taken(Step::Execution, &linked)
            }
            Step::Knowledge | Step::Learning if !late.is_empty() => {
                taken(Step::Execution, &format!("{} linked", named(&late)))
            }
            Step::Execution | Step::Knowledge | Step::Learning if task.standing => None,
            Step::Execution | Step::Knowledge
                if (!merged.is_empty() || self.reviews_alone(write, task)?)
                    && carrying
                        .iter()
                        .all(|url| seen.settles(url) && task.goes_on(*url).is_none())
                    && write.plan(&task.id)?.open_rows().is_empty() =>
            {
                let next = if step == Step::Execution {
                    Step::Knowledge
                } else {
                    Step::Learning
                };
                let ended = match merged.is_empty() {
                    true => format!("{} closed", named(&carrying)),
                    false => format!("{} merged", named(&merged)),
                };
                taken(next, &ended)
            }
            // The one wait for the daemon under the store's lock: only here is it known that the task would close.
            Step::Learning
                if task.open_blockers().is_empty()
                    && self.still_left(write, task)?.is_none() =>
            {
                let Some(questions) = self.all_ended(&task.id) else {
                    return Ok(None);
                };
                let roster = Roster::of(write)?;
                let members = self.unanswered(task, &roster, &questions)?;
                match task.learned_owed.is_none() && !members.is_empty() {
                    true => Some(LearnedOwed { members }.into()),
                    false => taken(Step::Done, "the work is done"),
                }
            }
            _ => None,
        })
    }
}
