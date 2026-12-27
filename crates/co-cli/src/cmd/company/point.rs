//! `co point`: how a row builds the points of the owner, answered anew while it is in work.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    AnsweredPoint,
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Answer a point of the owner anew for a row of yours, once you see that it is built otherwise than you said: the newest
/// answer holds. `changed` asks the owner, and the row rests until he answers.
#[derive(Debug, Args)]
pub struct PointArgs {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
    /// The point and its answer: `P-0001.2=as asked`, `P-0001.2=changed: <what>; why: <why>` or `P-0001.2=in <row>: <why>`.
    #[arg(required = true, value_name = "point=answer")]
    points: Vec<AnsweredPoint>,
}

impl Command for PointArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::default().rows([&self.row]).within(&self.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let PointArgs { id, row, points } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let words: Vec<&str> = row.split_whitespace().collect();
        let (row, open) = co.answer_points(&id, &words, &points)?;
        for point in &points {
            ctx.out.print(format_args!("{id}/{row}: {point}\n"))?;
        }
        for asked in open {
            ctx.out.print(format_args!(
                "{asked} still asks the owner about the answer before: `co answer {asked} --take-back` takes it off.\n"
            ))?;
        }
        ctx.out.print(co.put_points(&id, &row, place)?)?;
        Ok(ExitCode::SUCCESS)
    }
}
