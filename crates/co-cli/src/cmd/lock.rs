//! `lock`: the switch of the lock of macOS that members' commands start under.

use std::process::ExitCode;

use clap::Args;
use co_command::lock::LockFolder;
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::cmd::msg::Print as _;
use crate::{Checked, Command, Context};

/// `co lock on` and `co lock off`.
#[derive(Debug, Args)]
pub struct LockArgs {
    /// Whether the lock holds from the next command on.
    #[arg(value_enum)]
    turn: Turn,
}

/// Which way the switch goes.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum Turn {
    /// Members' commands start under it.
    On,
    /// Every command starts without it.
    Off,
}

impl Command for LockArgs {
    /// The way back from a lock that stops good commands waits on no queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// A command under the lock can't write the switch, so macOS refuses a member.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let said = |e| Refusal::new(format!("co lock: {e}"));
        let lock = LockFolder::of(ctx.company.home()?).map_err(said)?;
        lock.switch(matches!(self.turn, Turn::On)).map_err(said)?;
        ctx.out.print(match self.turn {
            Turn::On => "the lock holds from the next command on\n",
            Turn::Off => "the lock is off from the next command on\n",
        })?;
        Ok(ExitCode::SUCCESS)
    }
}
