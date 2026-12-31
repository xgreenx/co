//! The row for what a merged request left open: each finding that no later review judged goes into the task's plan, so
//! somebody mends it. With a medium or a high one, which a person merged over, the row stands first in its task. The row and
//! the line that says which findings it holds are one write, so a finding stands in one row alone, however often this runs. A
//! small finding on a file that an open row of small findings names already goes into that row, while none of its requests is
//! open. Any other that comes later makes a row of its own.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
    slice,
};

use co_core::{
    Body,
    Cell as _,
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
    spec::SERVES_NONE,
    steps::{
        GivenSteps,
        StepText,
    },
    task::{
        Of,
        OpenFinding,
        Task,
        Tasks as _,
        TookFindings,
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
    "a test fails for each finding of the row that one can show",
    "each finding of the row is mended",
    "merged: the findings are mended",
];

/// The findings of a merged request that go into one row.
struct Left<'t> {
    task: &'t Task,
    change: &'t ChangeName,
    repo: Repo,
    findings: Vec<OpenFinding<'t>>,
}

impl<'t> Left<'t> {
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

    /// What `one` says and of which place, on one line.
    fn says(one: &OpenFinding<'_>) -> String {
        let text: Vec<&str> = one.tags.text.split_whitespace().collect();
        format!("{} At `{}`", text.join(" "), one.tags.place)
    }

    /// Its findings one by one, the first with the number `from`: what each says, where it is and who found it.
    fn listed(&self, from: usize) -> String {
        let findings = (from..).zip(&self.findings).map(|(number, one)| {
            let by = self.task.reviewer(&one.raised.by, one.verdict);
            let severity = match one.severity {
                Severity::Low => String::new(),
                severity => format!("{severity}: "),
            };
            format!("({number}) {severity}{}, found by {by}.", Left::says(one))
        });
        findings.collect::<Vec<_>>().join(" ")
    }

    /// What the row is, with its findings.
    fn text(&self) -> String {
        let (request, findings) = (self.request(), self.listed(1));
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

    /// The line that says that the row `id` holds them.
    fn held_by(&self, id: &str) -> Leftover {
        Leftover {
            url: self.change.clone().into(),
            row: id.to_owned(),
            findings: self.findings.iter().map(|one| one.raised.clone()).collect(),
        }
    }

    /// Takes out the small findings that open rows of small findings of `plan` take, by the row that takes them: each names the
    /// finding's file in the same repository, and none of its requests is open, whose reviews would not have read it.
    fn joining(&mut self, plan: &Plan) -> BTreeMap<String, Left<'t>> {
        let made = self
            .task
            .events
            .iter()
            .filter_map(|event| match &event.body {
                Body::Leftover(made) => Some(made.row.as_str()),
                _ => None,
            });
        let made: BTreeSet<&str> = made.collect();
        let rows: Vec<Row> = plan
            .open_rows()
            .into_iter()
            .filter(|row| {
                made.contains(row.id())
                    && self
                        .task
                        .open_requests_of(row.id(), Of::Any)
                        .next()
                        .is_none()
            })
            .collect();
        let mut joining: BTreeMap<String, Left<'t>> = BTreeMap::new();
        for one in mem::take(&mut self.findings) {
            let file = Place(&one.tags.place).word();
            let takes = |row: &&Row| {
                let named = row.paths_in(slice::from_ref(&self.repo));
                named.iter().any(|(repo, path)| {
                    repo.as_deref() == Some(self.repo.name())
                        && Some(path.as_str()) == file
                })
            };
            match rows
                .iter()
                .find(takes)
                .filter(|_| one.severity == Severity::Low)
            {
                Some(row) => joining
                    .entry(row.id().to_owned())
                    .or_insert_with(|| Left {
                        task: self.task,
                        change: self.change,
                        repo: self.repo.clone(),
                        findings: Vec::new(),
                    })
                    .findings
                    .push(one),
                None => self.findings.push(one),
            }
        }
        joining
    }

    /// The text of `plan` with them in its row `id`, behind those that it holds. One that says the same of the same place as
    /// one of these is named there by who found it alone.
    fn beside(&self, plan: &Plan, id: &str) -> Result<String, Refusal> {
        let mut line = plan
            .open_row(id)
            .ok_or_else(|| {
                Refusal::new(format!("{} has no open row {id}", self.task.id))
            })?
            .line;
        let before = line.clone();
        let mut new = Left {
            repo: self.repo.clone(),
            findings: Vec::new(),
            ..*self
        };
        for one in &self.findings {
            let found = format!("{}, found by", Left::says(one)).cell();
            match line.contains(&found) {
                true => {
                    let by = self.task.reviewer(&one.raised.by, one.verdict);
                    line = line.replace(&found, &format!("{found} {by} and"));
                }
                false => new.findings.push(one.clone()),
            }
        }
        let plan = Plan::from(plan.with_line(&before, &line).as_str());
        // What two reviewers say alike has one number.
        let held = (1..)
            .take_while(|number| line.contains(&format!("({number}) ")))
            .count();
        let more = (!new.findings.is_empty())
            .then(|| format!("From {}: {}", self.request(), new.listed(held + 1)));
        let is_small = plan
            .lines()
            .any(|row| row.text().trim() == line && row.cell("points") == Some("1"));
        let grows = is_small && held + new.findings.len() > ONE_POINT;
        let points = grows.then(|| NewCell {
            heading: "points".to_owned(),
            text: "2".to_owned(),
        });
        plan.with_cells_of(id, points.as_slice(), more.as_deref())
            .map_err(Refusal::of)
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
        let its_last = rows.iter().rfind(|row| own.iter().any(|id| id == row.id()));
        let below = its_last.or(rows.last()).ok_or_else(|| {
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
            // It mends, and builds none of the features that the request's own rows name.
            ("feature", SERVES_NONE.to_owned()),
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
    /// Writes the findings that the merged `change` of `task_id` left open into the plan, with the lines that name them, all in
    /// one write: those that an open row of such findings [takes](Left::joining) go into it, the others make one row, the
    /// gravest first, which stands before the task's other rows where one is medium or high. Answers the rows.
    pub fn leave_over(
        &mut self,
        task_id: &TaskId,
        change: &ChangeName,
    ) -> Result<Vec<TookFindings>, CompanyError> {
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
                return Ok(Vec::new());
            }
            let mut findings = task.kept_findings(change);
            findings.sort_by_key(|one| Reverse(one.severity));
            if findings.is_empty() {
                return Ok(Vec::new());
            }
            let repo = task.repo_of(change).ok_or_else(|| {
                Refusal::new(format!("{change} has no repository in {task_id}."))
            })?;
            let mut left = Left {
                task: &task,
                change,
                repo,
                findings,
            };
            let file = HandFile::Plan;
            let held = Plan::from(write.text(task_id.as_str(), file.file())?.as_str());
            let id = left.row_id(&held);
            let joining = left.joining(&held);
            let has_own = !left.findings.is_empty();
            // One replacement: the next would find rows that no landed plan holds.
            self.replaces_plan(write, task_id, |plan| {
                let mut plan = plan.clone();
                let mut text = String::new();
                for (id, part) in &joining {
                    text = part.beside(&plan, id)?;
                    plan = Plan::from(text.as_str());
                }
                if has_own {
                    text = left.over(&plan, &id, &staff)?.0;
                }
                Ok(text)
            })?;
            for (id, part) in &joining {
                self.append(write, task_id.as_str(), part.held_by(id).into(), None)?;
            }
            let taker = |id: &str| held.open_row(id)?.taker().map(str::to_owned);
            let mut rows: Vec<TookFindings> = joining
                .into_keys()
                .map(|row| TookFindings {
                    taker: taker(&row),
                    row,
                })
                .collect();
            if !has_own {
                return Ok(rows);
            }
            let (_, points) = left.over(&held, &id, &staff)?;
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
            self.append(write, task_id.as_str(), left.held_by(&id).into(), None)?;
            rows.push(TookFindings {
                row: id,
                taker: None,
            });
            Ok(rows)
        })
    }
}
