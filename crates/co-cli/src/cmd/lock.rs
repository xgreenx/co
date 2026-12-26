//! `lock`: the switch of the lock of macOS that members' commands start under, and the look for what it leaves open.

use std::error::Error;
use std::process::ExitCode;

use clap::Args;
use co_command::lock::{Gap, LockFolder};
use co_core::{Build, Refusal};
use co_messages::queue::QueueCheck;

use crate::cmd::hook::repaired::ShellToml;
use crate::cmd::msg::Print as _;
use crate::{Checked, Command, Context, NO};

/// `co lock on`, `co lock off` and `co lock check`.
#[derive(Debug, Args)]
pub struct LockArgs {
    /// What to do with the lock.
    #[arg(value_enum)]
    act: Act,
}

/// What is done with the lock.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum Act {
    /// Members' commands start under it from the next one on; what it leaves open is printed.
    On,
    /// Every command starts without it from the next one on.
    Off,
    /// Goes through everything in the closed places and prints what can be read under the lock all the same.
    Check,
}

impl LockArgs {
    fn refused(error: &dyn Error) -> Refusal {
        Refusal::new(format!("co lock: {error}"))
    }

    /// What the table of the main checkout closes and leaves open; nothing where it has no lock.
    fn gaps(ctx: &Context<'_>, folder: &LockFolder) -> Result<Vec<Gap>, Refusal> {
        let build = Build::at(ctx.company.main_checkout()?.join("build"));
        let shell = ShellToml::of(&build).map_err(|e| LockArgs::refused(&e))?;
        let gaps = shell.lock.map(|lock| lock.gaps(folder.home())).transpose();
        Ok(gaps.map_err(|e| LockArgs::refused(&e))?.unwrap_or_default())
    }
}

impl Command for LockArgs {
    /// The way back from a lock that stops good commands waits on no queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// A command under the lock can neither write the switch nor look into a closed place, so macOS refuses a member.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let folder = LockFolder::of(ctx.company.home()?).map_err(|e| LockArgs::refused(&e))?;
        let switch = |on| folder.switch(on).map_err(|e| LockArgs::refused(&e));
        match self.act {
            Act::Off => {
                switch(false)?;
                ctx.out.print("the lock is off from the next command on\n")?;
                return Ok(ExitCode::SUCCESS);
            }
            Act::On => {
                switch(true)?;
                ctx.out.print("the lock holds from the next command on\n")?;
            }
            Act::Check => {}
        }
        let gaps = LockArgs::gaps(ctx, &folder)?;
        for gap in &gaps {
            ctx.out.print(format_args!("{gap}\n"))?;
        }
        Ok(match self.act {
            Act::Check if !gaps.is_empty() => ExitCode::from(NO),
            Act::Check => {
                ctx.out.print("nothing in the closed places reads under the lock\n")?;
                ExitCode::SUCCESS
            }
            Act::On | Act::Off => ExitCode::SUCCESS,
        })
    }
}
