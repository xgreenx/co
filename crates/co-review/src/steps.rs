//! The steps in which a row of a plan is built: who writes them, how many there are, and who says that one is done.

use std::fmt;

use co_core::{
    At,
    MANAGER,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_store::{
    Plan,
    Points,
    Row,
    RowState,
    called::called,
    order::Subtask,
    steps::{
        GivenSteps,
        RowList,
        RowStep,
        RowSteps,
        Sight,
        StepList,
        StepRow,
        Steps,
    },
    store::Write,
    task::Tasks as _,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    plan::{
        HandFile,
        Planned,
        Rewrite,
    },
};

/// A row whose steps hold more than one merge to come, so more than one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apart {
    row: Subtask,
    merges: usize,
}

impl Apart {
    /// `row` with `steps`, where several merges are still to come.
    pub fn of(row: &Subtask, steps: &Steps) -> Option<Apart> {
        let merges = steps.merges_left();
        (merges > 1).then(|| Apart {
            row: row.clone(),
            merges,
        })
    }
}

impl fmt::Display for Apart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Apart { row, merges } = self;
        writeln!(
            f,
            "{row} has {merges} open steps `merged:`. Does it need more than one request? Then each is a row of its own, which \
             the {:#} writes with `co plan row {}/<new row> --below {} …`: two members build them at once. One that needs \
             another names it in its `after` cell.",
            called(TEAM_LEAD),
            row.task,
            row.row
        )
    }
}

/// The steps of a row after a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stepped {
    /// The steps as they stand.
    pub steps: Steps,
    /// Those that were done and are no longer among them.
    pub lost: Vec<RowStep>,
    /// Whether the row was done and is open again.
    pub reopened: bool,
}

impl Company<'_> {
    /// Writes `given` as the steps of `row`, for one of its owners or the task's team lead or manager. A step whose text
    /// stays keeps its mark.
    pub fn write_steps(
        &mut self,
        row: &Subtask,
        given: &GivenSteps,
    ) -> Result<Stepped, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let points = self.stepped_row(write, row)?.points;
            let lines = self.step_lines(write, row, points, given)?;
            let before = RowSteps::written(&*write, row.task.as_str())?;
            let before = before.of_row(&row.row).cloned().unwrap_or_default();
            let steps = self.add_steps(write, row, &lines)?;
            Ok(Stepped {
                lost: before.undone_by(&steps).cloned().collect(),
                steps,
                reopened: false,
            })
        })
    }

    /// Marks the step of `row` that a reader counts as `number` as done, or as open again where not `done`, for the same
    /// writers. A row that is done is open again with the step that says it was seen live: it is done once that was.
    pub fn mark_step(
        &mut self,
        row: &Subtask,
        number: usize,
        done: bool,
    ) -> Result<Stepped, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let stands = self.stepped_row(write, row)?;
            let steps = RowSteps::of(&*write, row.task.as_str())?;
            let steps = steps.of_row(&row.row).ok_or_else(|| {
                Refusal::new(format!(
                    "{row} has no steps yet: write them with `co plan steps {row} --body-file -`, a line each"
                ))
            })?;
            let step = steps
                .numbered(number)
                .ok_or_else(|| Refusal::new(format!("{row} has {} steps, and no step {number}", steps.all())))?;
            if step.mark.is_some() == done {
                return Ok(Stepped {
                    steps: steps.clone(),
                    lost: Vec::new(),
                    reopened: false,
                });
            }
            let look = !done && step.text.sight() == Some(Sight::Live);
            if let Some(shown) = step.shown.as_ref().filter(|_| !look) {
                return Err(Refusal::new(format!("`co` saw `{shown}`, so `{}` is done", step.text)).into());
            }
            if done && step.text.sight().is_some() && !steps.takes_by_hand(step) {
                return Err(Refusal::new(format!(
                    "`co` marks `{}` by itself: a step `request:` with a request linked to the row, `merged:` with its \
                     merge, `live:` with `co finish --seen`. By hand it is marked for a request that was over before \
                     the row had steps, and none is left",
                    step.text
                ))
                .into());
            }
            let (at, session) = (At::from(write.now()), &self.session.id);
            let line = match done {
                true => StepRow::done(at, session, &row.row, &step.text),
                false => StepRow::reopened(at, session, &row.row, &step.text),
            };
            let reopened = look && RowState::ended(&stands) == Some(RowState::Done);
            if reopened {
                self.write_state(write, &row.task, &stands, "open")?;
            }
            Ok(Stepped {
                steps: self.add_steps(write, row, &[line])?,
                lost: Vec::new(),
                reopened,
            })
        })
    }

    /// The steps of `row` as they stand, for any reader; empty where nobody wrote any.
    pub fn steps_of(&self, row: &Subtask) -> Result<Steps, CompanyError> {
        let store = self.store;
        store.load(row.task.as_str())?;
        let plan = store.plan(row.task.as_str())?;
        plan.one_row(&row.row).map_err(Refusal::of)?;
        let steps = RowSteps::of(&**store, row.task.as_str())?;
        Ok(steps.of_row(&row.row).cloned().unwrap_or_default())
    }

    /// Refused where a row of `points` has another number of steps than `list`, its last one lasts, or one of them holds a
    /// credential.
    fn fits(
        &self,
        row: &Subtask,
        points: Option<Points>,
        list: &StepList,
    ) -> Result<(), Refusal> {
        let wanted = StepList::wanted(points);
        if !wanted.contains(&list.iter().len()) {
            return Err(Refusal::new(format!(
                "{} steps for {row}: a row of its size has {} to {}, the last of them how one sees that it works",
                list.iter().len(),
                wanted.start(),
                wanted.end()
            )));
        }
        if let Some(step) = list.look()
            && let Some(span) = step.lasts()
        {
            return Err(Refusal::new(format!(
                "the last step of {row} takes `{span}`: {step}\nA row ends with one look at it live. Measure on a copy or a \
                 trial daemon, in a step before the merge, and let the last step say what one look shows. What only time \
                 shows is a reminder, which holds no row: `co remind add <YYYY-MM-DD> \"<what to see>\" --row {row}`"
            )));
        }
        list.iter()
            .try_for_each(|step| self.clean(&step.to_string()))
    }

    /// The lines that hold `given` as the steps of `row`, a row of `points`.
    fn step_lines(
        &self,
        write: &Write<'_>,
        row: &Subtask,
        points: Option<Points>,
        given: &GivenSteps,
    ) -> Result<Vec<StepRow>, CompanyError> {
        let (at, session) = (At::from(write.now()), &self.session.id);
        match given {
            GivenSteps::List(list) => {
                self.fits(row, points, list)?;
                Ok(vec![StepRow::written(at, session, &row.row, list.clone())])
            }
            GivenSteps::From(from) => {
                let held = RowSteps::written(write, from.task.as_str())?;
                let steps = held.of_row(&from.row).ok_or_else(|| {
                    Refusal::new(format!(
                        "{from} has no steps that {row} could take over"
                    ))
                })?;
                Ok(StepRow::moved(at, session, &row.row, from, steps))
            }
        }
    }

    /// The lines that hold the steps `rewrite` gives with the plan `text`, each for a row that stands there.
    pub(crate) fn step_rows(
        &self,
        write: &Write<'_>,
        rewrite: &Rewrite<'_>,
        text: &str,
    ) -> Result<Vec<StepRow>, CompanyError> {
        let plan = Plan::from(text);
        let mut lines = Vec::new();
        for RowList { row, steps } in rewrite.steps {
            let stands = plan.one_row(row).map_err(Refusal::of)?;
            let named = Subtask {
                task: rewrite.task_id.clone(),
                row: row.clone(),
            };
            lines.extend(self.step_lines(write, &named, stands.points, steps)?);
        }
        Ok(lines)
    }

    /// Why `rewrite` is not written over `held`: the company asks for the steps of each new row, and it gives none for one.
    pub(crate) fn stepless(&self, rewrite: &Rewrite<'_>, held: &str) -> Option<Refusal> {
        if !self.config.routing.asks_steps || rewrite.file != HandFile::Plan {
            return None;
        }
        let mut new = Plan::from(rewrite.text).new_rows(&Plan::from(held));
        new.retain(|row| rewrite.steps.iter().all(|given| given.row != row.id()));
        let first = new.first()?;
        let wanted = StepList::wanted(first.points);
        let ids: Vec<String> = new.iter().map(|row| format!("`{}`", row.id())).collect();
        let example = match wanted.contains(&1) {
            true => "- live: <how one sees that it works>",
            false => {
                "- <what is done first>\n- merged: <what the pull request brings>\n- live: <how one sees that it works>"
            }
        };
        Some(Refusal::new(format!(
            "a new row comes with the steps in which it is built, and {} came without: write them into a file and add \
             `--steps-file <the file>`. `{}` takes {} to {}, a line each:\n{example}\nWith a whole plan.md the row's name \
             stands on a line above its steps, and in a file of features they are the row's `steps`. A row that had \
             another name takes its steps along: `- from {}/<the name before>` alone.",
            ids.join(", "),
            first.id(),
            wanted.start(),
            wanted.end(),
            rewrite.task_id
        )))
    }

    /// The steps that the write `planned` of a plan of `task` left behind: those of each row that was open, that it
    /// dropped or whose name it took out, and whose steps no other row of the plan took over.
    pub fn steps_left(
        &self,
        task: &TaskId,
        planned: &Planned,
    ) -> Result<Vec<(String, Steps)>, CompanyError> {
        if planned.file != HandFile::Plan {
            return Ok(Vec::new());
        }
        let after = Plan::from(planned.after.as_str()).rows();
        let mut gone = Plan::from(planned.before.as_str()).open_rows();
        let goes_on = |row: &Row| RowState::ended(row) != Some(RowState::Dropped);
        gone.retain(|row| {
            !after
                .iter()
                .any(|stands| stands.id() == row.id() && goes_on(stands))
        });
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let steps = RowSteps::of(&**self.store, task.as_str())?;
        let left = gone.iter().filter_map(|row| {
            let from = Subtask {
                task: task.clone(),
                row: row.id().to_owned(),
            };
            let went = after.iter().any(|stands| {
                steps
                    .of_row(stands.id())
                    .is_some_and(|steps| steps.came_from(&from))
            });
            let left = steps.of_row(row.id()).filter(|_| !went)?;
            Some((from.row, left.clone()))
        });
        Ok(left.collect())
    }

    /// The rows that the write `planned` of a plan of `task` opened with steps for more than one request.
    pub fn apart(
        &self,
        task: &TaskId,
        planned: &Planned,
    ) -> Result<Vec<Apart>, CompanyError> {
        if planned.file != HandFile::Plan {
            return Ok(Vec::new());
        }
        let before = Plan::from(planned.before.as_str());
        let new = Plan::from(planned.after.as_str()).new_rows(&before);
        if new.is_empty() {
            return Ok(Vec::new());
        }
        let steps = RowSteps::of(&**self.store, task.as_str())?;
        let apart = new.iter().filter_map(|row| {
            let named = Subtask {
                task: task.clone(),
                row: row.id().to_owned(),
            };
            Apart::of(&named, steps.of_row(row.id())?)
        });
        Ok(apart.collect())
    }

    /// The done steps that `lines`, which `write` is about to add to `task`, take out of its rows, each with its row.
    pub(crate) fn steps_lost(
        write: &Write<'_>,
        task: &TaskId,
        lines: &[StepRow],
    ) -> Result<Vec<(String, RowStep)>, CompanyError> {
        if lines.is_empty() {
            return Ok(Vec::new());
        }
        let before = RowSteps::written(write, task.as_str())?;
        let after = before.with(lines);
        Ok(before.lost_in(&after))
    }

    /// The row `named`, for whoever may write its steps.
    fn stepped_row(
        &self,
        write: &Write<'_>,
        named: &Subtask,
    ) -> Result<Row, CompanyError> {
        let task = write.load(named.task.as_str())?;
        if !task.open() {
            return Err(Refusal::new(format!(
                "{} is closed; its rows stay as they are.",
                task.id
            ))
            .into());
        }
        let row = write
            .plan(&task.id)?
            .one_row(&named.row)
            .map_err(Refusal::of)?;
        let staff = self.staff()?;
        let own = self.member_of(&task, &staff).unwrap_or(&self.session.id);
        let leads = matches!(self.role(&task, &staff), Some(TEAM_LEAD | MANAGER));
        if !leads && !row.owned_by(task.name_of(own, &staff)) {
            return Err(Refusal::new(format!(
                "the steps of {named} are written by its owner or the {:#}: its owner cell reads '{}'.",
                called(TEAM_LEAD),
                row.owner
            ))
            .into());
        }
        Ok(row)
    }

    fn add_steps(
        &self,
        write: &mut Write<'_>,
        row: &Subtask,
        lines: &[StepRow],
    ) -> Result<Steps, CompanyError> {
        write.add_task_rows(row.task.as_str(), lines, "steps")?;
        let steps = RowSteps::of(&*write, row.task.as_str())?;
        Ok(steps.of_row(&row.row).cloned().unwrap_or_default())
    }
}
