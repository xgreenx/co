//! `co summary`: how far a plan row is, by whoever worked on it last.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::summary::SummaryOf;

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::{
        BodyFile,
        Print,
    },
};

/// Print the newest summary of a row, or write one for a row of yours: what is done and where, what is left with the next
/// step first, what was tried and failed, what you promised, and every limit that holds for it. Your next conversation and
/// whoever goes on with the row read it.
#[derive(Debug, Args)]
pub struct SummaryArgs {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
    /// The summary, which takes the place of the one before; - reads standard input.
    #[arg(long)]
    body_file: Option<BodyFile>,
}

impl Command for SummaryArgs {
    fn queue(&self) -> QueueCheck {
        match self.body_file {
            Some(_) => QueueCheck::Forward,
            None => QueueCheck::Read,
        }
    }

    fn about(&self) -> Option<About> {
        Some(About::default().rows([&self.row]).within(&self.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let SummaryArgs { id, row, body_file } = self;
        let place = &ctx.company;
        let Some(body) = body_file else {
            place.lets_read("co summary", &id)?;
            let said = SummaryOf::read(&**place.reader()?, &id, &row)?;
            ctx.out.print(format_args!("{said}\n"))?;
            return Ok(ExitCode::SUCCESS);
        };
        let text = body.read()?;
        let mut co = place.acting(place.store(&checked)?)?;
        let row = co.sum_up(&id, &row, &text)?;
        ctx.out
            .print(format_args!("{id}/{row}: its summary stands.\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
