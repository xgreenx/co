//! `co plan row`: one row of a task's plan, changed or added, without the rest of the file.

use std::fmt;

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_core::{
    ARCHITECT,
    CompanyRoles,
    DEVELOPER,
    MANAGER,
    PullRequestRef,
    Refusal,
    TaskId,
};
use co_github::GitHub;
use co_review::{
    company::Company,
    design::rows::Designed,
    plan::Planned,
    plan_row::RowWrite,
    split::SplitAnswer,
    steps::{
        Apart,
        ONE_LOOK,
        Stepped,
    },
};
use co_store::{
    NewCell,
    Points,
    Row,
    order::Subtask,
    steps::{
        GivenSteps,
        Sight,
        Steps,
    },
    task::{
        Of,
        Task,
    },
};

use crate::cmd::{
    company::design::DesignArgs,
    msg::BodyFile,
};

/// What `co plan` writes beside a whole file.
#[derive(Debug, Subcommand)]
pub enum PlanPart {
    /// write one row of plan.md over the plan as it stands: some of its cells, more text, or a new row below another; the
    /// checks of the whole file hold (its manager or team lead)
    Row(PlanRowArgs),
    /// the steps in which a row is built, printed, written or marked done (its owner, the task's manager or team lead)
    Steps(PlanStepsArgs),
    /// the rows of a row's merged design, from the `rows.md` beside it, into the plan: they take the row's place, and what
    /// waited for it waits for them; the checks of the whole file hold (its manager or team lead)
    Split(PlanSplitArgs),
}

/// `co plan split <task>/<row>`.
#[derive(Debug, Args)]
pub struct PlanSplitArgs {
    /// the row that was designed, such as T-0001/Menu
    pub row: Subtask,
    /// a later merged request of the task that changed the `rows.md` of the same design: its new rows alone are written
    #[arg(long, value_name = "link")]
    pub request: Option<PullRequestRef>,
}

/// What became of a row whose design was split into rows.
struct SplitTold<'a> {
    of: &'a Subtask,
    designed: &'a Designed,
}

impl fmt::Display for SplitTold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Designed { rows, waiting, .. } = self.designed;
        writeln!(f, "{} is now: {}", self.of, rows.join(", "))?;
        if !waiting.is_empty() {
            writeln!(
                f,
                "These rows of other plans wait for it still, and the lead of each hears so, with the new rows:"
            )?;
        }
        waiting
            .iter()
            .try_for_each(|(task, row)| writeln!(f, "- {task}/{}", row.id()))
    }
}

impl PlanSplitArgs {
    /// Writes the rows through `co`, read at `github`: what was written, and what to say of it.
    pub fn write(
        self,
        co: &mut Company<'_>,
        github: &impl GitHub,
    ) -> Result<(TaskId, Planned, String), Refusal> {
        let design = co.merged_design(github, &self.row, self.request.as_ref())?;
        let designed = co.takes_design(&self.row, &design)?;
        let told = SplitTold {
            of: &self.row,
            designed: &designed,
        }
        .to_string();
        Ok((self.row.task, designed.planned, told))
    }
}

/// `co plan steps <task>/<row>`.
#[derive(Debug, Args)]
pub struct PlanStepsArgs {
    /// the row, such as T-0001/Menu
    pub row: Subtask,
    /// its steps, a line each, in the order they are done: 3 to 7, or 1 for a row of 0 or 1 point; the last says how
    /// one sees that it works, in one look and not over an hour or a day; `co` marks by itself a step that begins
    /// with `request:`, `merged:` or `live:`, and your own before it: with the request whose link the step names,
    /// else with the row's next one that was not over when its first list was written; a step whose text stays keeps
    /// its mark; for a row that had another name or task, `from T-0001/Page` alone, which takes over the steps and
    /// marks it had there; - reads standard input
    #[arg(long, value_name = "path")]
    pub body_file: Option<BodyFile>,
    /// the step that is done, by its number in the list; of those that `co` marks only one for a request that was over
    /// before the row had steps
    #[arg(long, value_name = "number", conflicts_with = "body_file")]
    pub done: Option<usize>,
    /// the step that is not done after all, by its number in the list; with the step `live:` of a row that is done the
    /// row is open again
    #[arg(long, value_name = "number", conflicts_with_all = ["body_file", "done"])]
    pub open: Option<usize>,
}

/// A row's steps, each on a line with its number and whether it is done.
pub struct StepsTold<'a> {
    /// The row.
    pub row: &'a Subtask,
    /// Its steps.
    pub steps: &'a Steps,
}

impl fmt::Display for StepsTold<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}: {} steps done", self.row, self.steps)?;
        for (number, step) in (1..).zip(self.steps.iter()) {
            let mark = if step.mark.is_some() { "done" } else { "open" };
            writeln!(f, "{number}. {mark}: {}", step.text)?;
        }
        Ok(())
    }
}

impl PlanStepsArgs {
    /// Writes what is given through `co`, and says how the row's steps then stand.
    pub fn told(self, co: &mut Company<'_>) -> Result<String, Refusal> {
        let row = self.row;
        let writes = self.body_file.is_some();
        let stepped = match (self.body_file, self.done, self.open) {
            (Some(body), ..) => co.write_steps(&row, &body.parsed()?)?,
            (None, Some(number), _) => co.mark_step(&row, number, true)?,
            (None, None, Some(number)) => co.mark_step(&row, number, false)?,
            (None, None, None) => Stepped {
                steps: co.steps_of(&row)?,
                lost: Vec::new(),
                reopened: false,
            },
        };
        let mut told = StepsTold {
            row: &row,
            steps: &stepped.steps,
        }
        .to_string();
        match stepped.steps.merged_before() {
            0 => {}
            1 => {
                told.push_str("1 request merged before these steps were written: mark the step it did with `--done`.\n")
            }
            before => told.push_str(&format!(
                "{before} requests merged before these steps were written: mark each step they did with `--done`.\n"
            )),
        }
        if writes {
            let last = stepped.steps.iter().last();
            if last.and_then(|step| step.text.sight()) == Some(Sight::Live) {
                told.push_str(&format!("{ONE_LOOK}\n"));
            }
            let apart = Apart::of(&row, &stepped.steps);
            told.extend(apart.map(|apart| apart.to_string()));
        }
        if stepped.reopened {
            let Subtask { task, row } = &row;
            told.push_str(&format!(
                "The row is open again: `co finish {task} {row} --seen \"<what, where, what it showed>\"` ends it once you \
                 saw it work.\n"
            ));
        }
        for step in stepped.lost {
            told.push_str(&format!(
                "no longer a step, and its mark went with it: {}\n",
                step.text
            ));
        }
        Ok(told)
    }
}

/// `co plan row <task>/<row>`.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("what").required(true).multiple(true))]
pub struct PlanRowArgs {
    /// the row, such as T-0001/Menu
    pub row: Subtask,
    /// a cell by its column, once for each: state=open, points=3, "after=Fee, T-0002 Page"; an empty text empties it.
    /// "shares=T-0002/Marks: the marks of the page" names a row of another repository that does one thing with this one,
    /// and what both hold to: whoever writes, reviews or merges one side is asked for the other. `shares=none` where there
    /// is none. `co` adds that column to a table without it
    #[arg(long = "set", value_name = "column=text", group = "what")]
    pub cells: Vec<NewCell>,
    /// more text at the end of the row's first cell; of a new row, all of its text behind its name, which `co`
    /// writes itself
    #[arg(long, value_name = "text", group = "what")]
    pub add: Option<String>,
    /// write a new row, right below this one of the same plan
    #[arg(long, value_name = "row", requires = "add")]
    pub below: Option<String>,
    /// where the row is new or split anew: why no other split delivers sooner in solid quality, as `co plan` takes it
    #[arg(long, value_name = "path")]
    pub split_file: Option<BodyFile>,
    /// where the row has 13 points or more: a role that writes its design beside an architect and a developer, once for
    /// each; `architect` alone where nobody else does. The design is opened in the same call, as `co pr design` does it
    #[arg(long, value_name = "role")]
    pub role: Vec<String>,
    /// of a new row, the steps in which it is built, as `co plan steps` takes them
    #[arg(long, value_name = "path", requires = "below")]
    pub steps_file: Option<BodyFile>,
}

impl PlanRowArgs {
    /// Whether it gives the row so many points that it is designed first.
    fn is_designed_first(&self) -> bool {
        let points = self
            .cells
            .iter()
            .filter(|cell| cell.heading.eq_ignore_ascii_case("points"));
        points
            .filter_map(|cell| cell.text.parse::<Points>().ok())
            .any(|points| points >= Points::DESIGNED)
    }

    /// How `--role` names who else writes a design in a company with `roles`.
    fn asked(roles: &CompanyRoles) -> String {
        let others: Vec<&str> = roles
            .reviewing()
            .filter(|role| ![ARCHITECT, DEVELOPER, MANAGER].contains(role))
            .collect();
        match others.is_empty() {
            true => "`--role architect`, since no other role here reviews".to_owned(),
            false => format!(
                "`--role <role>`, once for each, of {}, or `--role architect` where nobody else does",
                others.join(", ")
            ),
        }
    }

    /// The design to open once `co` wrote the row, where it stood as `held` before; none for a row that needs none, as one
    /// that somebody took or that has a design. Refused where the row needs one and nobody says who writes it, and for roles
    /// that can open none.
    pub(crate) fn design(
        &self,
        co: &Company<'_>,
        designs_first: bool,
        task: &Task,
        held: Option<&Row>,
    ) -> Result<Option<DesignArgs>, Refusal> {
        let merged = task.merged_design(&self.row.row);
        if self.role.is_empty() {
            let is_built = held.is_some_and(|row| row.taker().is_some());
            let has_design = merged
                .or_else(|| task.open_requests_of(&self.row.row, Of::Design).next())
                .is_some();
            if !designs_first || is_built || has_design || !self.is_designed_first() {
                return Ok(None);
            }
            return Err(Refusal::new(format!(
                "a row of {} points or more is designed and split before anybody builds it: name who writes the design of {} \
                 beside an architect and a developer, {}",
                Points::DESIGNED,
                self.row,
                PlanRowArgs::asked(&co.config.roles)
            )));
        }
        if let Some(merged) = merged {
            return Err(Refusal::new(format!(
                "{} has its design: {merged}, which is merged: leave `--role` out",
                self.row
            )));
        }
        co.designers(&self.row, &self.role)?;
        Ok(Some(DesignArgs {
            row: self.row.clone(),
            role: self.role.clone(),
        }))
    }

    /// Writes the row through `co`: its task, and what was written.
    pub fn write(self, co: &mut Company<'_>) -> Result<(TaskId, Planned), Refusal> {
        let split = self.split_file.as_ref().map(BodyFile::read).transpose()?;
        let split = split
            .as_deref()
            .map_or(SplitAnswer::Missing, SplitAnswer::Given);
        let steps = self
            .steps_file
            .as_ref()
            .map(BodyFile::parsed::<GivenSteps>)
            .transpose()?;
        let Subtask { task, row } = self.row;
        let write = RowWrite {
            row: &row,
            below: self.below.as_deref(),
            cells: &self.cells,
            more: self.add.as_deref(),
            steps: steps.as_ref(),
        };
        let planned = co.plan_row(&task, write, split)?;
        Ok((task, planned))
    }
}
