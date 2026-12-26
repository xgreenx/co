//! `co route`: a task's triage answers.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;

use super::Keys;
use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print,
};

/// Record the triage answers (manager).
#[derive(Debug, Args)]
pub struct RouteArgs {
    /// The task.
    id: TaskId,
    /// Comma-separated keys answered yes; the rest are no.
    #[arg(long, default_value = "")]
    yes: Keys,
}

impl Command for RouteArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let RouteArgs { id, yes } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let task = co.route(id.as_str(), &yes.set())?;
        let route = task
            .route
            .as_ref()
            .ok_or_else(|| Refusal::new(format!("{id} holds no route")))?;
        let agree = match route.agree.is_empty() {
            true => String::new(),
            false => format!(", agreement from {}", route.agree.join(", ")),
        };
        out.print(format_args!("{}: {}{agree}\n", task.id, route.name))?;
        Ok(ExitCode::SUCCESS)
    }
}
