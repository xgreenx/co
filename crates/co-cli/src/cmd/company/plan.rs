//! `co plan`: a hand file of a task written whole, one row of its plan, or the steps of one.

use std::{
    convert::Infallible,
    fs,
    path::PathBuf,
    process::ExitCode,
    str::FromStr,
};

use clap::Args;
use co_core::{
    Refusal,
    StaffLimits,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::{
    new_features::NewFeatures,
    plan::{
        HandFile,
        Rewrite,
    },
    split::SplitAnswer,
};
use co_store::{
    Plan,
    large_row::ReadByHand,
    steps::RowLists,
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    Checked,
    Command,
    Context,
    Output,
    about::About,
    cmd::{
        ledger::decision::OtherwiseFlags,
        msg::{
            BodyFile,
            Print,
        },
        plan_row::{
            PlanPart,
            PlanRowArgs,
            PlanSplitArgs,
            PlanStepsArgs,
        },
    },
};

/// Write a task's plan.md, discovery.md, threat-model.md or spec.md whole (its manager or team lead), or its intake.md, the
/// owner's words (its manager). `co plan row` writes one row of plan.md without the rest, and `co plan steps` the steps
/// in which a row is built.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct PlanArgs {
    /// The task.
    #[arg(required = true)]
    id: Option<TaskId>,
    /// plan.md, discovery.md, threat-model.md, intake.md or spec.md, the features.
    #[arg(required = true)]
    file: Option<HandFile>,
    /// The whole text; - reads standard input.
    #[arg(long, required_unless_present = "features")]
    body_file: Option<BodyFile>,
    /// The text the body was built from: a copy of `.tasks/<id>/<file>` saved before the body was written.
    #[arg(long, required_unless_present = "features")]
    base_file: Option<BaseFile>,
    /// With spec.md: a file of new features, each written with the row of the plan that builds it.
    #[arg(long, conflicts_with_all = ["body_file", "base_file", "same"])]
    features: Option<PathBuf>,
    /// With spec.md: a feature whose sentence this text only words anew, so what was built of it still counts. Any
    /// other changed sentence asks for something new.
    #[arg(long, value_delimiter = ',')]
    same: Vec<String>,
    /// With a write that opens rows of the plan or splits them anew: why no other split delivers sooner in solid
    /// quality. Without it the command prints what it counts in the plan and what to answer.
    #[arg(long)]
    split_file: Option<BodyFile>,
    /// With plan.md: the steps in which its rows are built, each row's name on a line and below it its steps, each
    /// behind `- `. `co plan steps` writes those of one row.
    #[arg(long, conflicts_with = "features")]
    steps_file: Option<BodyFile>,
    /// With a write that opens rows of the plan or changes what they do: what they do otherwise than the owner's orders.
    #[command(flatten)]
    otherwise: OtherwiseFlags,
    /// What else to write.
    #[command(subcommand)]
    part: Option<PlanPart>,
}

impl Command for PlanArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        match &self.part {
            Some(
                PlanPart::Row(PlanRowArgs { row, .. })
                | PlanPart::Steps(PlanStepsArgs { row, .. })
                | PlanPart::Split(PlanSplitArgs { row, .. }),
            ) => Some(About::default().rows([&row.row]).within(&row.task)),
            None => None,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let PlanArgs {
            id,
            file,
            body_file,
            base_file,
            features,
            same,
            split_file,
            steps_file,
            otherwise,
            part,
        } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        match part {
            Some(PlanPart::Row(row)) => {
                let limits = place.build().limits().map_err(Refusal::of)?;
                let held = store.text(row.row.task.as_str(), HandFile::Plan.file())?;
                let task = store.load(row.row.task.as_str())?;
                let design = row.design(&co, &limits, &task, &held)?;
                let before = store.plan(row.row.task.as_str())?;
                let (id, planned) = row.write(&mut co)?;
                place.tell_planned(out, store, &id, &[planned])?;
                let new = NewByHand {
                    limits: &limits,
                    before: &before,
                    task: &store.load(id.as_str())?,
                    after: &*store.plan(id.as_str())?,
                };
                new.print(out)?;
                if let Some(design) = design {
                    let (row, who) = (design.row.clone(), design.who.clone());
                    let opened = design.opens(place, &mut place.judging(store)?, out);
                    // The row is written, and nobody takes it before its design.
                    opened.map_err(|why| {
                        Refusal::new(format!(
                            "{row} is written and its design is not open: {}. `co pr design {row}{who}` opens it",
                            why.reason()
                        ))
                    })?;
                }
                return Ok(ExitCode::SUCCESS);
            }
            Some(PlanPart::Steps(steps)) => {
                out.print(steps.told(&mut co)?)?;
                return Ok(ExitCode::SUCCESS);
            }
            Some(PlanPart::Split(split)) => {
                let github = place.github()?;
                let (id, planned, told) = split.write(&mut co, &github)?;
                place.tell_planned(out, store, &id, &[planned])?;
                out.print(told)?;
                return Ok(ExitCode::SUCCESS);
            }
            None => {}
        }
        let (Some(id), Some(file)) = (id, file) else {
            return Err(Refusal::new("name the task and the file"));
        };
        let split = split_file.map(|file| file.read()).transpose()?;
        let split = split
            .as_deref()
            .map_or(SplitAnswer::Missing, SplitAnswer::Given);
        let says = otherwise.says();
        let word = otherwise.answer(&says);
        let RowLists(steps) = steps_file
            .as_ref()
            .map(BodyFile::parsed)
            .transpose()?
            .unwrap_or_default();
        let before = match file {
            HandFile::Plan => {
                let limits = place.build().limits().map_err(Refusal::of)?;
                Some((limits, store.plan(id.as_str())?))
            }
            _ => None,
        };
        let planned = match (features, body_file, base_file) {
            (Some(features), _, _) if file == HandFile::Spec => {
                co.plan_features(&id, &NewFeatures::read(&features)?, split, word)?
            }
            (None, Some(body_file), Some(base_file)) => {
                let (text, base) = (body_file.read()?, base_file.read()?);
                vec![co.plan(&Rewrite {
                    task_id: &id,
                    file,
                    text: &text,
                    base: Some(&base),
                    same: &same,
                    split,
                    word,
                    steps: &steps,
                })?]
            }
            _ => {
                return Err(Refusal::new(
                    "`--features` goes with spec.md; any other text needs --body-file and --base-file.",
                ));
            }
        };
        place.tell_planned(out, store, &id, &planned)?;
        if let Some((limits, before)) = before {
            let new = NewByHand {
                limits: &limits,
                before: &before,
                task: &store.load(id.as_str())?,
                after: &*store.plan(id.as_str())?,
            };
            new.print(out)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// The open rows whose design is read by hand since a write of their plan, and was not before.
struct NewByHand<'a> {
    limits: &'a StaffLimits,
    before: &'a Plan,
    task: &'a Task,
    after: &'a Plan,
}

impl NewByHand<'_> {
    fn print(&self, out: &mut dyn Output) -> Result<(), Refusal> {
        let by_hand = |row| ReadByHand::of(self.limits, self.task, row);
        for row in self.after.every().iter().filter(|row| row.open()) {
            let before = self.before.of_id(row.id()).next();
            if row.taker().is_none()
                && before.and_then(by_hand).is_none()
                && let Some(by_hand) = by_hand(row)
            {
                out.print(format_args!("{by_hand}\n"))?;
            }
        }
        Ok(())
    }
}

/// The file `co plan --base-file` names: the text the body was built from, a copy of the task's file saved before the
/// body was written.
#[derive(Clone, Debug)]
pub(crate) struct BaseFile(BodyFile);

impl FromStr for BaseFile {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<BaseFile, Infallible> {
        BodyFile::from_str(text).map(BaseFile)
    }
}

impl BaseFile {
    /// The text it holds; standard input, which carries the body, is refused.
    fn read(&self) -> Result<String, Refusal> {
        match &self.0 {
            BodyFile::Stdin => Err(Refusal::new(
                "--base-file names a file, not standard input: save a copy of `.tasks/<task>/<file>` to one first.",
            )),
            BodyFile::Path(path) => fs::read_to_string(path).map_err(|e| {
                Refusal::new(format!("cannot read --base-file {}: {e}.", path.display()))
            }),
            BodyFile::Text(text) => Ok(text.clone()),
        }
    }
}
