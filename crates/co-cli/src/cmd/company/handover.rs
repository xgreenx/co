//! `co handover`: a manager's open tasks given to the next one.

use std::process::ExitCode;

use clap::Args;
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::msg::Print,
};

/// End an old manager session's place on the open tasks a new one manages too (manager).
#[derive(Debug, Args)]
pub struct HandoverArgs {
    /// The manager session that leaves, local_… or a headless session id.
    old: String,
    /// The session that manages each of its open tasks.
    new: String,
}

impl Command for HandoverArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let HandoverArgs { old, new } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        // The user database's home, where `co` reads its own session: `HOME` points at no records of a
        // command's choosing.
        let moved = co.handover(&old, &new, &Company::user_records()?)?;
        match moved.is_empty() {
            true => out.print(format_args!("{old} manages no open task\n"))?,
            false => out.print(
                moved
                    .iter()
                    .map(|line| format!("{line}\n"))
                    .collect::<String>(),
            )?,
        }
        Ok(ExitCode::SUCCESS)
    }
}
