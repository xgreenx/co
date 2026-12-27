//! `co unassign`: a member's role on a task ended.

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
    cmd::msg::Print,
};

/// End one member's role on a running task (manager).
#[derive(Debug, Args)]
pub struct UnassignArgs {
    /// The task.
    id: TaskId,
    /// The member's session id or name.
    member: String,
}

impl Command for UnassignArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let UnassignArgs { id, member } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let said = co.unassign(&id, &member)?;
        out.print(format_args!("{said}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
