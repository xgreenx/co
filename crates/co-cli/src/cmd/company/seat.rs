//! `co pr take` and `co change take`: a review taken; `co pr leave` and `co change leave`: one given back.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    ChangeName,
    Refusal,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_watch::calls::{
    LeaveRoute,
    TakeRoute,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        Print,
    },
};

/// Take a review: the seat of this change that is open to your role, or without a link the one that has waited longest. It
/// prints what the ask says that you get for it, and your verdict ends that ask. A second time, for a review of yours that
/// takes longer, it keeps the seat for as long again.
#[derive(Debug, Args)]
pub struct SeatArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: Option<ChangeName>,
}

impl Command for SeatArgs {
    /// Someone else's request waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let ask = ask::<TakeRoute>(ctx.company.daemon()?, &self.url, ANSWER)?;
        ctx.out.print(format_args!("{ask}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// Give back a review that you took: its seat is open to your role again at once, and at this commit you hear no more of it.
#[derive(Debug, Args)]
pub struct SeatLeaveArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: ChangeName,
}

impl Command for SeatLeaveArgs {
    /// Its role waits for the seat, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let said = ask::<LeaveRoute>(ctx.company.daemon()?, &self.url, ANSWER)?;
        ctx.out.print(format_args!("{said}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
