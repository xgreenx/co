//! `co plan row`: one row of a task's plan, changed or added, without the rest of the file.

use std::fmt;

use clap::{
    ArgGroup,
    Args,
    Subcommand,
};
use co_core::{
    PullRequestRef,
    Refusal,
    StaffLimits,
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
        ENDS_MERGED,
        Stepped,
    },
};
use co_store::{
    NewCell,
    RISK,
    large_row::{
        LargeRow,
        ReadByHand,
    },
    order::Subtask,
    steps::{
        GivenSteps,
        Sight,
        Steps,
    },
    task::Task,
};

use crate::cmd::{
    company::design::{
        DesignArgs,
        WhoReads,
    },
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
    /// its steps, a line each, in the order they are done: 3 to 7, or 1 for a row of 0 or 1 point; the last is the
    /// merge, with which the row is done; `co` marks by itself a step that begins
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
                told.push_str(&format!("{ENDS_MERGED}\n"));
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
    /// is none. "risk=money, keys" names what a row of 8 points touches, of money, keys, sign-in, private data and shared
    /// format, or `risk=none`. `co` adds either column to a table without it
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
    /// where the row is designed first, as one of 13 points or one of 8 whose `risk` names something: its design is opened
    /// in the same call, as `co pr design` does it
    #[command(flatten)]
    pub who: WhoReads,
    /// of a new row, the steps in which it is built, as `co plan steps` takes them
    #[arg(long, value_name = "path", requires = "below")]
    pub steps_file: Option<BodyFile>,
}

impl PlanRowArgs {
    /// Whether it says how much work the row is, or what it touches.
    fn is_sized(&self) -> bool {
        let sizes = |cell: &NewCell| {
            let is = |heading: &str| cell.heading.eq_ignore_ascii_case(heading);
            is("points") || is(RISK)
        };
        self.cells.iter().any(sizes)
    }

    /// What it writes of the row, with these `steps`.
    fn write_of<'a>(&'a self, steps: Option<&'a GivenSteps>) -> RowWrite<'a> {
        RowWrite {
            row: &self.row.row,
            below: self.below.as_deref(),
            cells: &self.cells,
            more: self.add.as_deref(),
            steps,
        }
    }

    /// The design to open once `co` wrote the row over the plan `held` of `task`; none for a row that needs none, as one that
    /// somebody took or that has a design. Refused for one whose design nobody could read.
    pub(crate) fn design(
        &self,
        co: &Company<'_>,
        limits: &StaffLimits,
        task: &Task,
        held: &str,
    ) -> Result<Option<DesignArgs>, Refusal> {
        let merged = task.merged_design(&self.row.row);
        let asked = !self.who.is_empty();
        if !asked && !(limits.designs_first_in(&task.id) && self.is_sized()) {
            return Ok(None);
        }
        if let Some(merged) = merged.filter(|_| asked) {
            return Err(Refusal::new(format!(
                "{} has its design: {merged}, which is merged: leave `--role` and `--without` out",
                self.row
            )));
        }
        let row = self.write_of(None).row_over(held)?;
        let has_design = task.has_design(&self.row.row);
        if !asked && (has_design || LargeRow::of(task, &row).is_none()) {
            return Ok(None);
        }
        let risk = row.risk.map_err(Refusal::of)?.unwrap_or_default();
        co.design_readers(&self.row, &risk, self.who.asked())?;
        Ok(Some(DesignArgs {
            row: self.row.clone(),
            who: self.who.clone(),
        }))
    }

    /// What to say where the row, written over the plan `held` of `task`, needs a design that the members of the task read by hand.
    pub(crate) fn read_by_hand(
        &self,
        limits: &StaffLimits,
        task: &Task,
        held: &str,
    ) -> Result<Option<String>, Refusal> {
        if !self.is_sized() {
            return Ok(None);
        }
        let row = self.write_of(None).row_over(held)?;
        let by_hand = ReadByHand::of(limits, task, &row);
        let by_hand = by_hand.filter(|_| row.taker().is_none());
        Ok(by_hand.map(|by_hand| by_hand.to_string()))
    }

    /// Whether the row, written over the plan `held`, names something now that a security auditor reads.
    pub(crate) fn is_audited(&self, held: &str) -> Result<bool, Refusal> {
        let names = |cell: &NewCell| cell.heading.eq_ignore_ascii_case(RISK);
        if !self.cells.iter().any(names) {
            return Ok(false);
        }
        let risk = self.write_of(None).row_over(held)?.risk;
        let risk = risk.map_err(Refusal::of)?;
        Ok(risk.is_some_and(|risk| risk.is_audited()))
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
        let planned =
            co.plan_row(&self.row.task, self.write_of(steps.as_ref()), split)?;
        Ok((self.row.task, planned))
    }
}
