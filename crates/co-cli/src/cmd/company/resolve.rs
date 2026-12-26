//! `co resolve`: the decision on a blocker of a task's own log.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
};

/// Record the decision on a blocker `B1`; a question, `Q-0001`, takes `co answer`.
#[derive(Debug, Args)]
pub struct ResolveArgs {
    /// The task.
    id: TaskId,
    /// The blocker, B1, B2, ….
    blocker: String,
    /// The decision.
    decision: String,
}

impl Command for ResolveArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let mut co = place.acting(place.store(&checked)?)?;
        co.resolve(&self.id, &self.blocker, &self.decision)?;
        Ok(ExitCode::SUCCESS)
    }
}
