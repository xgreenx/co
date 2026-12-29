//! The row for what a merged request left open: each finding that no later review judged goes into the task's plan, so
//! somebody mends it. With a medium or a high one, which a person merged over, the row stands first in its task. The row and
//! the line that says which findings it holds are one write, so a finding stands in one row alone, however often this runs. A
//! finding that comes after it makes a row of its own.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
};

use co_core::{
    ChangeName,
    DEVELOPER,
    Leftover,
    Refusal,
    Repo,
    Severity,
    TaskId,
};
use co_store::{
    NewCell,
    Plan,
    Points,
    Row,
    order::{
        End,
        Put,
        Subtask,
    },
    roster::Roster,
    steps::{
        GivenSteps,
        StepText,
    },
    task::{
        Of,
        OpenFinding,
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    findings::Place,
    plan::HandFile,
};

/// How many findings make a row of one point; more make one of two.
const ONE_POINT: usize = 3;
/// The steps of each such row.
const STEPS: [&str; 3] = [
    "each finding of the row is mended, with a test that failed before where one can show it",
    "merged: the findings are mended",
    "live: what each finding named does now what it asked for",
];

/// The findings of a merged request that go into one row.
struct Left<'t> {
    task: &'t Task,
    change: &'t ChangeName,
    repo: Repo,
    findings: Vec<OpenFinding<'t>>,
}

impl Left<'_> {
    /// Whether a medium or a high finding is among them, over which `co` merges nothing by itself.
    fn is_serious(&self) -> bool {
        self.findings.iter().any(|one| one.severity > Severity::Low)
    }

    /// How the request is named in the row: its link, or its number where it shows none.
    fn request(&self) -> String {
        let shown = self.task.shown_by(self.change);
        shown.map_or_else(|| self.change.to_string(), ToString::to_string)
    }

    /// A name for the row that `plan` has not: `Left`, then the request's number.
    fn row_id(&self, plan: &Plan) -> String {
        let request = self.request();
        let number = request.rsplit(['/', '-']).next().unwrap_or_default();
        let first = format!("Left{number}");
        let rows = plan.rows();
        let is_free = |id: &String| rows.iter().all(|row| row.id() != id);
        let more = (2..).map(|nth: usize| format!("{first}n{nth}"));
        let mut names = std::iter::once(first.clone()).chain(more);
        names.find(is_free).unwrap_or(first)
    }

    /// What the row is: each finding, where it is and who found it.
    fn text(&self) -> String {
        let findings = (1..).zip(&self.findings).map(|(number, one)| {
            let text: Vec<&str> = one.tags.text.split_whitespace().collect();
            let by = self.task.reviewer(&one.raised.by, one.verdict);
            let severity = match one.severity {
                Severity::Low => String::new(),
                severity => format!("{severity}: "),
            };
            format!(
                "({number}) {severity}{} At `{}`, found by {by}.",
                text.join(" "),
                one.tags.place
            )
        });
        let findings: Vec<String> = findings.collect();
        let (request, findings) = (self.request(), findings.join(" "));
        match self.is_serious() {
            true => {
                format!("findings on {request} left open at a merge by hand. {findings}")
            }
            false => format!(
                "small findings that the reviews of {request} left open at its merge. {findings}"
            ),
        }
    }

    /// The files that the findings name.
    fn files(&self) -> String {
        let named = self
            .findings
            .iter()
            .filter_map(|one| Place(&one.tags.place).word());
        let files: BTreeSet<&str> = named.collect();
        let files: Vec<&str> = files.into_iter().collect();
        format!("{}: {}", self.repo, files.join(", "))
    }

    /// Whose row it is meant to be: the request's author, where that is a developer of the company.
    fn owner(&self, staff: &Roster) -> String {
        let author = self.task.self_reviewer(self.change);
        let author = author
            .and_then(|id| staff.by_session(id))
            .filter(|member| member.role == DEVELOPER);
        author.map_or_else(
            || format!("free ({DEVELOPER})"),
            |member| member.name.clone(),
        )
    }

    /// The features of the request's rows in `plan`; `none` where they name none.
    fn feature(&self, rows: &[&Row]) -> String {
        let features: BTreeSet<String> = rows
            .iter()
            .flat_map(|row| &row.features)
            .map(ToString::to_string)
            .collect();
        match features.is_empty() {
            true => "none".to_owned(),
            false => features.into_iter().collect::<Vec<_>>().join(", "),
        }
    }

    /// The text of `plan` with the row `id` below the request's own, or below the last one; and how large it is.
    fn over(
        &self,
        plan: &Plan,
        id: &str,
        staff: &Roster,
    ) -> Result<(String, Points), Refusal> {
        let points: Points = match self.findings.len() {
            ..=ONE_POINT => "1",
            _ => "2",
        }
        .parse()
        .map_err(Refusal::of)?;
        let own = self.task.rows_of(self.change, Of::Any);
        let rows = plan.rows();
        let its: Vec<&Row> = rows
            .iter()
            .filter(|row| own.iter().any(|id| id == row.id()))
            .collect();
        let below = its.last().copied().or(rows.last()).ok_or_else(|| {
            Refusal::new(format!("the plan of {} has no table", self.task.id))
        })?;
        let line = plan.lines().find(|line| line.text().trim() == below.line);
        let (what, why) = match self.is_serious() {
            true => (
                "Faults that a change went in with are mended.",
                "A person merged it while its reviews asked for the mend.",
            ),
            false => (
                "Small faults that reviewers found in a merged change are mended.",
                "The change went in with them written down.",
            ),
        };
        let cells = [
            ("owner", self.owner(staff)),
            ("files it owns", self.files()),
            ("files", self.files()),
            ("points", points.to_string()),
            ("feature", self.feature(&its)),
            ("what", what.to_owned()),
            ("why", why.to_owned()),
            ("gives", "No known fault is lost.".to_owned()),
        ];
        let cells: Vec<NewCell> = cells
            .into_iter()
            .filter(|(heading, _)| {
                line.as_ref()
                    .is_some_and(|line| line.cell(heading).is_some())
            })
            .map(|(heading, text)| NewCell {
                heading: heading.to_owned(),
                text,
            })
            .collect();
        let label = format!("{id}: {}", self.text());
        let text = plan
            .with_row_below(below.id(), &label, &cells)
            .map_err(Refusal::of)?;
        Ok((text, points))
    }
}

impl Company<'_> {
    /// Writes the findings that the merged `change` of `task_id` left open into the plan as one row, the gravest first, with
    /// the line that names them and, where one is medium or high, its place before the task's other rows, all in one write.
    /// Answers the row's id; none where nothing is left.
    pub fn leave_over(
        &mut self,
        task_id: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, CompanyError> {
        let store = self.store;
        let staff = self.staff()?;
        let steps: Vec<StepText> = STEPS
            .iter()
            .map(|step| step.parse().map_err(Refusal::of))
            .collect::<Result<_, _>>()?;
        let steps = GivenSteps::try_from(steps).map_err(Refusal::of)?;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            if !task.merged(change) {
                return Ok(None);
            }
            let mut findings = task.kept_findings(change);
            findings.sort_by_key(|one| Reverse(one.severity));
            if findings.is_empty() {
                return Ok(None);
            }
            let repo = task.repo_of(change).ok_or_else(|| {
                Refusal::new(format!("{change} has no repository in {task_id}."))
            })?;
            let left = Left {
                task: &task,
                change,
                repo,
                findings,
            };
            let file = HandFile::Plan;
            let held = Plan::from(write.text(task_id.as_str(), file.file())?.as_str());
            let id = left.row_id(&held);
            let (_, points) = left.over(&held, &id, &staff)?;
            let line = Leftover {
                url: change.clone().into(),
                row: id.clone(),
                findings: left.findings.iter().map(|one| one.raised.clone()).collect(),
            };
            self.replaces_plan(write, task_id, |plan| {
                Ok(left.over(plan, &id, &staff)?.0)
            })?;
            let row = Subtask {
                task: task_id.clone(),
                row: id.clone(),
            };
            let steps = self.step_lines(write, &row, Some(points), &steps)?;
            write.add_task_rows(task_id.as_str(), &steps, "steps")?;
            if left.is_serious() {
                let at = End::First.place();
                self.put_within(write, &Put::Row { row, at }, None)?;
            }
            self.append(write, task_id.as_str(), line.into(), None)?;
            Ok(Some(id))
        })
    }
}
