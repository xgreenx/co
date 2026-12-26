//! `co pr halves`: how many pull requests stand in each half of the lot.

use std::process::ExitCode;

use clap::Args;
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// How many pull requests stand in each half of the lot of build/questions.toml, and how many of each a review
/// asked for changes, once both halves are full.
#[derive(Debug, Args)]
pub struct HalvesArgs {}

impl Command for HalvesArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        ctx.out.print(ctx.company.looking()?.halves()?)?;
        Ok(ExitCode::SUCCESS)
    }
}
