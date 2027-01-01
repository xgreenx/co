//! `co step`: a task moved to its next step.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::company::Company;
use co_store::task::Step;

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print,
};

/// Move the task to its next step (manager, team lead).
#[derive(Debug, Args)]
pub struct StepArgs {
    /// The task.
    id: TaskId,
    /// The step it moves to.
    step: Step,
    /// With done: closes a stopped or finished task from any step; after `stopped: …` nobody is
    /// asked what they learned. A task that co opened for a coworker's request is closed by its team lead too, and
    /// the note says why.
    #[arg(long, default_value = "")]
    note: String,
}

impl Command for StepArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let StepArgs { id, step, note } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        co.step(id.as_str(), step, &note)?;
        if step == Step::Done {
            let unbuilt = Company::unbuilt(&**store, &id)?;
            if !unbuilt.is_empty() {
                out.print(format_args!(
                    "{id} is closed with features that no row built: {}. Each still wanted goes to an open \
                     task, by `co plan <task> spec.md --features <file>`.\n",
                    unbuilt.join(", ")
                ))?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
