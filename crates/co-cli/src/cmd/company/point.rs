//! `co point`: how a row builds the points of the owner, answered anew while it is in work.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    SaidPoint,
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
/// answer holds. `changed` asks the owner, and the row rests until he answers. Unless he says yes, the point is open again.
#[derive(Debug, Args)]
pub struct PointArgs {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
    /// The point and its answer: `P-0001.2=as asked`, `P-0001.2=changed: <what>; why: <why>`, `P-0001.2=in <row>: <why>`, or
    /// `P-0001.2=agreed d1` where it is that difference from the order.
    #[arg(required = true, value_name = "point=answer")]
    points: Vec<SaidPoint>,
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
        let points = co.answers_named(&id, &words, &points)?;
        let said = co.answer_points(&id, &words, &points)?;
        let row = &said.row;
        for point in &points {
            ctx.out.print(format_args!("{id}/{row}: {point}\n"))?;
        }
        ctx.out.print(&said)?;
        ctx.out.print(co.put_points(&id, row, place, true)?)?;
        Ok(ExitCode::SUCCESS)
    }
}
