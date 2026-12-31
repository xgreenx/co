//! The rows for what merged requests left open: each finding that no later review judged goes into a plan, so somebody mends
//! it. A row and the lines that say which findings it holds are one write, so a finding stands in one row alone, however often
//! this runs.
//!
//! What was to be mended before the merge, over which a person merged, makes a row of the request's own task at once, first in
//! its order. What the reviews left for later waits where it is stored until a row of it is due: [`FULL`] findings on one
//! repository, or fewer once the oldest merged [`WAITS`] ago. That row is written whole, into the task that `later` of
//! `reviews.toml` names, else into the request's own.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
    sync::Arc,
};

use co_core::{
    At,
    ChangeName,
    DEVELOPER,
    Leftover,
    MANAGER,
    Refusal,
    Repo,
    ReposAdded,
    TEAM_LEAD,
    TaskId,
    daemon::Route,
};
use co_store::{
    NewCell,
    Plan,
    Points,
    called::called,
    order::{
        End,
        Put,
        Subtask,
    },
    roster::{
        Directory,
        Roster,
    },
    spec::SERVES_NONE,
    steps::{
        GivenSteps,
        StepText,
    },
    store::Write,
    task::{
        LeftBy,
        MergedFinding,
        Of,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    findings::Place,
};

/// How many findings that a merge by hand left make a row of one point; more make one of two.
const ONE_POINT: usize = 3;
/// The points of a row of findings for later.
const LATER_POINTS: &str = "2";
/// How many findings for later make a full row.
const FULL: usize = 8;
/// How long after its merge a finding for later waits for a full row.
const WAITS: SignedDuration = SignedDuration::from_hours(24);
/// `findings.row`: the daemon writes the findings for later that wait on a repository, or on all where none is named, into rows
/// at once, for a team lead or the manager. It answers the rows.
pub struct FindingsRowRoute;

impl Route for FindingsRowRoute {
    const NAME: &'static str = "findings.row";
    type Ask = Option<Repo>;
    type Answer = Vec<String>;
}

/// The steps of each such row.
const STEPS: [&str; 3] = [
    "a test fails for each finding of the row that one can show",
    "each finding of the row is mended",
    "merged: the findings are mended",
];

/// An open finding of a merged change.
#[derive(Clone)]
struct Found<'t> {
    task: &'t Task,
    change: ChangeName,
    merged: At,
    one: MergedFinding<'t>,
}

impl<'t> Found<'t> {
    /// Those of `left`, which `task` holds.
    fn of(task: &'t Task, left: LeftBy<'t>) -> impl Iterator<Item = Found<'t>> {
        let LeftBy {
            change,
            merged,
            findings,
        } = left;
        findings.into_iter().map(move |one| Found {
            task,
            change: change.clone(),
            merged,
            one,
        })
    }

    /// How its request is named in a row: its link, or its number where it shows none.
    fn request(&self) -> String {
        let shown = self.task.shown_by(&self.change);
        shown.map_or_else(|| self.change.to_string(), ToString::to_string)
    }

    /// What it says, of which place, and who found it, on one line.
    fn says(&self) -> String {
        let text: Vec<&str> = self.one.tags.text.split_whitespace().collect();
        format!(
            "{} At `{}`, found by {}",
            text.join(" "),
            self.one.tags.place,
            self.task.reviewer(&self.one.raised.by, self.one.verdict)
        )
    }
}

/// The findings of one row, all of one repository.
struct Holds<'t> {
    repo: Repo,
    findings: Vec<Found<'t>>,
}

/// A row of findings before it stands in a plan.
struct NewRow {
    id: String,
    text: String,
    owner: String,
    files: String,
    points: Points,
    what: &'static str,
    why: &'static str,
}

impl NewRow {
    /// Its first cell.
    fn label(&self) -> String {
        format!("{}: {}", self.id, self.text)
    }

    /// The others, by their headings.
    fn cells(&self) -> [(&'static str, String); 7] {
        [
            ("owner", self.owner.clone()),
            ("files", self.files.clone()),
            ("points", self.points.to_string()),
            // It mends, and builds none of the features that the request's own rows name.
            ("feature", SERVES_NONE.to_owned()),
            ("what", self.what.to_owned()),
            ("why", self.why.to_owned()),
            ("gives", "No known fault is lost.".to_owned()),
        ]
    }

    /// The text of `plan` with it as the last row.
    fn last_in(&self, plan: &Plan) -> String {
        let cells = self.cells();
        let more: Vec<(&str, &str)> = cells
            .iter()
            .map(|(heading, text)| (*heading, text.as_str()))
            .collect();
        plan.with_new_row(&self.label(), &[("state", "open")], &more)
    }

    /// The text of `plan` with it right below the row `below`.
    fn below(&self, plan: &Plan, below: &str) -> Result<String, Refusal> {
        let row = plan.one_row(below).map_err(Refusal::of)?;
        let line = plan.lines().find(|line| line.text().trim() == row.line);
        let has = |heading: &str| {
            let line = line.as_ref();
            line.is_some_and(|line| line.cell(heading).is_some())
        };
        // The column of the files goes by either name.
        let cells = self.cells().into_iter();
        let cells: Vec<NewCell> = cells
            .filter(|(heading, _)| {
                has(heading) || *heading == "files" && has("files it owns")
            })
            .map(|(heading, text)| NewCell {
                heading: heading.to_owned(),
                text,
            })
            .collect();
        plan.with_row_below(below, &self.label(), &cells)
            .map_err(Refusal::of)
    }
}

impl<'t> Holds<'t> {
    /// The files that they name.
    fn files(&self) -> String {
        let named = self
            .findings
            .iter()
            .filter_map(|found| Place(&found.one.tags.place).word());
        let files: BTreeSet<&str> = named.collect();
        let files: Vec<&str> = files.into_iter().collect();
        format!("{}: {}", self.repo, files.join(", "))
    }

    /// The row `id` for those that a person merged over, the gravest first.
    fn over(&self, id: String, owner: String) -> Result<NewRow, Refusal> {
        let points = match self.findings.len() {
            ..=ONE_POINT => "1",
            _ => "2",
        };
        let findings = (1..).zip(&self.findings).map(|(number, found)| {
            format!("({number}) {}: {}.", found.one.severity, found.says())
        });
        let findings: Vec<String> = findings.collect();
        let request = self.findings.first().map(Found::request);
        Ok(NewRow {
            id,
            text: format!(
                "findings on {} left open at a merge by hand. {}",
                request.unwrap_or_default(),
                findings.join(" ")
            ),
            owner,
            files: self.files(),
            points: points.parse().map_err(Refusal::of)?,
            what: "Faults that a change went in with are mended.",
            why: "A person merged it while its reviews asked for the mend.",
        })
    }

    /// The row `id` for those that the reviews left for later.
    fn later(&self, id: String) -> Result<NewRow, Refusal> {
        let findings = (1..).zip(&self.findings).map(|(number, found)| {
            format!("({number}) {} in {}.", found.says(), found.request())
        });
        let findings: Vec<String> = findings.collect();
        Ok(NewRow {
            id,
            text: format!(
                "findings on {} that its reviews left for later. {}",
                self.repo,
                findings.join(" ")
            ),
            owner: format!("free ({DEVELOPER})"),
            files: self.files(),
            points: LATER_POINTS.parse().map_err(Refusal::of)?,
            what: "Small faults that reviewers found in merged changes are mended.",
            why: "The changes went in with them written down.",
        })
    }

    /// The lines that say that `row` holds them, one for each change, each for the log of the change's task.
    fn lines(&self, row: &Subtask) -> Vec<(String, Leftover)> {
        let mut by_change: Vec<(&Found<'t>, Vec<_>)> = Vec::new();
        for found in &self.findings {
            let raised = found.one.raised.clone();
            let same = by_change.iter_mut().find(|(one, _)| {
                one.task.id == found.task.id && one.change == found.change
            });
            match same {
                Some((_, findings)) => findings.push(raised),
                None => by_change.push((found, vec![raised])),
            }
        }
        let lines = by_change.into_iter().map(|(found, findings)| {
            let elsewhere = found.task.id != row.task.as_str();
            let line = Leftover {
                url: found.change.clone().into(),
                task: elsewhere.then(|| row.task.clone()),
                row: row.row.clone(),
                findings,
            };
            (found.task.id.clone(), line)
        });
        lines.collect()
    }

    /// A name that no row of `plan` has: `Left`, then the number of the request that they were left on.
    fn row_id(&self, plan: &Plan) -> String {
        let request = self.findings.first().map(Found::request);
        let request = request.unwrap_or_default();
        let number = request.rsplit(['/', '-']).next().unwrap_or_default();
        let first = format!("Left{number}");
        let more = (2..).map(|nth: usize| format!("{first}n{nth}"));
        let names = iter::once(first.clone()).chain(more);
        plan.free_ids(names).next().unwrap_or(first.clone())
    }
}

/// Which findings for later go into rows.
#[derive(Clone, Copy, Debug)]
pub enum Which<'r> {
    /// Those whose row is due.
    Due,
    /// All that wait on this repository, or on each where none is named.
    All(Option<&'r Repo>),
}

impl Which<'_> {
    /// Those of `waiting`, of one repository and the oldest first, that go into rows at `now`, by their rows.
    fn rows<'t>(
        self,
        repo: &Repo,
        mut waiting: Vec<Found<'t>>,
        now: Timestamp,
    ) -> Vec<Holds<'t>> {
        let full = waiting.len() - waiting.len() % FULL;
        let is_due = match self {
            Which::Due => waiting
                .get(full)
                .is_some_and(|oldest| now.duration_since(oldest.merged.into()) >= WAITS),
            Which::All(only) => only.is_none_or(|only| only == repo),
        };
        if !is_due {
            waiting.truncate(full);
        }
        let rows = waiting.chunks(FULL).map(|findings| Holds {
            repo: repo.clone(),
            findings: findings.to_vec(),
        });
        rows.collect()
    }
}

/// What waits for later in all tasks, by the task whose plan takes it and by repository.
pub(crate) struct Later<'t>(BTreeMap<TaskId, BTreeMap<Repo, Vec<Found<'t>>>>);

impl<'t> Later<'t> {
    /// Of `tasks`, for the plan of the task `into`, or of each one's own where none is named.
    fn of(tasks: &'t [Arc<Task>], into: Option<&TaskId>) -> Result<Later<'t>, Refusal> {
        let mut later: BTreeMap<TaskId, BTreeMap<Repo, Vec<Found<'t>>>> = BTreeMap::new();
        for task in tasks {
            // Without a task that gathers them a closed one has no plan to take them.
            if into.is_none() && !task.open() {
                continue;
            }
            for left in task.left_for_later() {
                let Some(repo) = task.repo_of(&left.change) else {
                    continue;
                };
                let target = match into {
                    Some(into) => into.clone(),
                    None => task.id.parse().map_err(Refusal::of)?,
                };
                let waiting = later.entry(target).or_default().entry(repo).or_default();
                waiting.extend(Found::of(task, left));
            }
        }
        for waiting in later.values_mut().flat_map(BTreeMap::values_mut) {
            waiting.sort_by_key(|found| found.merged);
        }
        Ok(Later(later))
    }

    /// The rows for the plan of `target` at `now`.
    fn rows(
        &mut self,
        target: &TaskId,
        which: Which<'_>,
        now: Timestamp,
    ) -> Vec<Holds<'t>> {
        let by_repo = self.0.remove(target).unwrap_or_default().into_iter();
        by_repo
            .flat_map(|(repo, waiting)| which.rows(&repo, waiting, now))
            .collect()
    }
}

impl Company<'_> {
    /// The steps of a row of findings.
    fn mending_steps() -> Result<GivenSteps, Refusal> {
        let steps = STEPS.iter().map(|step| step.parse().map_err(Refusal::of));
        let steps: Vec<StepText> = steps.collect::<Result<_, _>>()?;
        GivenSteps::try_from(steps).map_err(Refusal::of)
    }

    /// Writes down the steps of the new `row` of `points`, which `holds` them, and the lines that say so.
    fn holds_findings(
        &mut self,
        write: &mut Write<'_>,
        (row, points): (&Subtask, Points),
        holds: &Holds<'_>,
    ) -> Result<(), CompanyError> {
        let steps = self.step_lines(write, row, Some(points), &Self::mending_steps()?)?;
        write.add_task_rows(row.task.as_str(), &steps, "steps")?;
        for (task, line) in holds.lines(row) {
            self.append(write, &task, line.into(), None)?;
        }
        Ok(())
    }

    /// Writes the findings that a person merged over with `change` of `task_id` into its plan, as one row before the task's
    /// others, the gravest first. Answers the row; none where nothing is left.
    pub fn leave_over(
        &mut self,
        task_id: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, CompanyError> {
        let staff = self.staff()?;
        self.store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let mut left = task.left_for_now();
            left.retain(|left| left.change == *change);
            let mut findings: Vec<Found<'_>> = left
                .into_iter()
                .flat_map(|left| Found::of(&task, left))
                .collect();
            if findings.is_empty() {
                return Ok(None);
            }
            findings.sort_by_key(|found| Reverse(found.one.severity));
            let repo = task.repo_of(change).ok_or_else(|| {
                Refusal::new(format!("{change} has no repository in {task_id}."))
            })?;
            let holds = Holds { repo, findings };
            let held = write.plan(task_id.as_str())?;
            let new = holds.over(holds.row_id(&held), task.mender(change, &staff))?;
            let own = task.rows_of(change, Of::Any);
            let rows = held.rows();
            let its_last = rows.iter().rfind(|row| own.iter().any(|id| id == row.id()));
            let below = its_last.or(rows.last()).ok_or_else(|| {
                Refusal::new(format!("the plan of {task_id} has no table"))
            })?;
            self.replaces_plan(write, task_id, |plan| Ok(new.below(plan, below.id())?))?;
            let row = Subtask {
                task: task_id.clone(),
                row: new.id.clone(),
            };
            self.holds_findings(write, (&row, new.points), &holds)?;
            let at = End::First.place();
            self.put_within(write, &Put::Row { row, at }, None)?;
            Ok(Some(new.id))
        })
    }

    /// The tasks into whose plans rows of findings for later go now.
    pub fn later_due(&self) -> Result<Vec<TaskId>, CompanyError> {
        self.later_of(Which::Due)
    }

    /// The tasks into whose plans rows of `which` go now.
    fn later_of(&self, which: Which<'_>) -> Result<Vec<TaskId>, CompanyError> {
        let into = self.build.later_task()?;
        let tasks = self.store.tasks()?.tasks;
        let mut later = Later::of(&tasks, into.as_ref())?;
        let targets: Vec<TaskId> = later.0.keys().cloned().collect();
        let now = self.store.now();
        let due = targets
            .into_iter()
            .filter(|target| !later.rows(target, which, now).is_empty());
        Ok(due.collect())
    }

    /// Writes rows of `which` findings for later into the plan of `target`, each whole. Answers the rows.
    pub fn leave_for_later(
        &mut self,
        target: &TaskId,
        which: Which<'_>,
    ) -> Result<Vec<String>, CompanyError> {
        let into = self.build.later_task()?;
        self.store.write(|write| {
            let tasks = write.tasks()?.tasks;
            // Read again under the lock: another write may have ended one of them or put it into a row.
            let rows = Later::of(&tasks, into.as_ref())?.rows(target, which, write.now());
            if rows.is_empty() {
                return Ok(Vec::new());
            }
            let task = write.load(target.as_str())?;
            if !task.open() {
                return Err(Refusal::new(format!(
                    "{target} is closed, and the findings for later wait for its plan: name an open task under `later` of \
                     build/reviews.toml"
                ))
                .into());
            }
            // Whoever takes a row works in the repositories of its task.
            let new: BTreeSet<&Repo> = rows.iter().map(|holds| &holds.repo).collect();
            let new = new.into_iter().filter(|repo| !task.repos.contains(repo));
            let repos: Vec<String> = new.map(Repo::to_string).collect();
            if !repos.is_empty() {
                self.append(write, target.as_str(), ReposAdded { repos }.into(), None)?;
            }
            let held = write.plan(target.as_str())?;
            let ids = held.free_ids((1..).map(|nth: usize| format!("Later{nth}")));
            let new = rows.iter().zip(ids).map(|(holds, id)| holds.later(id));
            let new: Vec<NewRow> = new.collect::<Result<_, _>>()?;
            // One replacement: the next would find rows that no landed plan holds.
            self.replaces_plan(write, target, |plan| {
                let text = new.iter().fold(None, |text: Option<String>, row| {
                    let before = text.as_deref().map(Plan::from);
                    Some(row.last_in(before.as_ref().unwrap_or(plan)))
                });
                Ok(text.unwrap_or_default())
            })?;
            for (holds, new) in rows.iter().zip(&new) {
                let row = Subtask {
                    task: target.clone(),
                    row: new.id.clone(),
                };
                self.holds_findings(write, (&row, new.points), holds)?;
            }
            Ok(new.into_iter().map(|row| row.id).collect())
        })
    }

    /// Writes all findings for later that wait on `repo`, or on every repository, into rows at once, as the member `asks`
    /// wants it. Refused unless that is a team lead or the manager.
    pub fn leave_all_for_later(
        &mut self,
        asks: &str,
        repo: Option<&Repo>,
    ) -> Result<Vec<String>, CompanyError> {
        let directory = Directory::load(self.store.as_ref())?;
        let mut held = directory.held_by(asks);
        if !held.any(|role| [MANAGER, TEAM_LEAD].contains(&role)) {
            return Err(Refusal::new(format!(
                "to have findings written into a row at once belongs to the {} or the {}",
                called(MANAGER),
                called(TEAM_LEAD)
            ))
            .into());
        }
        let which = Which::All(repo);
        let mut rows = Vec::new();
        for target in self.later_of(which)? {
            let written = self.leave_for_later(&target, which)?;
            rows.extend(written.into_iter().map(|row| format!("{target}/{row}")));
        }
        Ok(rows)
    }
}

/// Who mends what a merge left.
trait Mender {
    /// Whose row what `change` left is meant to be: its author's, where that is a developer of the company.
    fn mender(&self, change: &ChangeName, staff: &Roster) -> String;
}

impl Mender for Task {
    fn mender(&self, change: &ChangeName, staff: &Roster) -> String {
        let author = self
            .self_reviewer(change)
            .and_then(|id| staff.by_session(id))
            .filter(|member| member.role == DEVELOPER);
        author.map_or_else(
            || format!("free ({DEVELOPER})"),
            |member| member.name.clone(),
        )
    }
}
