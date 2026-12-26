//! `co look`: the last look at a row whose work is merged.

use std::process::ExitCode;

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Found,
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::last_look::Settled;

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Look whether a row whose work is merged works live, for a member who never took it. It works: the row is over. It does
/// not: anybody of its role may take it, before all others.
#[derive(Debug, Args)]
pub struct LookArgs {
    #[command(subcommand)]
    what: What,
}

/// What is said of a look.
#[derive(Debug, Subcommand)]
enum What {
    /// Take the look at a row: it is yours until you say what you saw.
    Take(LookedRow),
    /// It works: the row is over. Refused while a request of it is open.
    Works(Saying),
    /// It does not work: the row is free again, with what you saw for whoever takes it.
    Fails(Saying),
    /// More is to come in a row that you built: nobody looks at what is merged before the next merge.
    Later(Saying),
    /// What there is to see has not happened yet: you keep the look.
    Waits(Saying),
}

/// The row a look is at.
#[derive(Debug, Args)]
struct LookedRow {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
}

/// A row and what is said of it.
#[derive(Debug, Args)]
struct Saying {
    #[command(flatten)]
    at: LookedRow,
    /// In one line: what you ran or looked at, where, and what it showed; with `waits`, what has to happen
    /// first, and with `later`, what comes.
    said: String,
}

impl What {
    fn at(&self) -> &LookedRow {
        match self {
            What::Take(at) => at,
            What::Works(saying)
            | What::Fails(saying)
            | What::Later(saying)
            | What::Waits(saying) => &saying.at,
        }
    }
}

impl Command for LookArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        let at = self.what.at();
        Some(About::default().rows([&at.row]).within(&at.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let settled = match self.what {
            What::Take(LookedRow { id, row }) => {
                let (_, row) = co.take_look(&id, &row)?;
                let row = row.id();
                out.print(format_args!(
                    "You have the look at row {row} of {id}. `co look works {id} {row} \"<what it showed>\"` ends the row, \
                     `co look fails` opens it again, and `co look waits` says what has to happen first.\n"
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Waits(Saying { at, said }) => {
                let (_, row) = co.look_waits(&at.id, &at.row, &said)?;
                out.print(format_args!(
                    "Noted: the look at row {} of {} waits, and stays yours.\n",
                    row.id(),
                    at.id
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Later(Saying { at, said }) => {
                let (_, row) = co.look_later(&at.id, &at.row, &said)?;
                out.print(format_args!(
                    "Noted: more comes in row {} of {}, and it stays yours. Link its next request with `co pr link`.\n",
                    row.id(),
                    at.id
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Works(Saying { at, said }) => {
                (co.settle_look(&at.id, &at.row, Found::Works(said))?, at.id)
            }
            What::Fails(Saying { at, said }) => {
                (co.settle_look(&at.id, &at.row, Found::Fails(said))?, at.id)
            }
        };
        match settled {
            (Settled::Closed(closed), id) => {
                out.print(&closed)?;
                let ended = Post { place, out }.rows_ended(&mut co, &id, &closed);
                Post::landed(ended, format!("the messages that rows of {id} are done"));
            }
            (Settled::Freed { task: _, row }, id) => out.print(format_args!(
                "Row {} of {id} is open again and stands before all others; whoever takes it reads what you saw.\n",
                row.id()
            ))?,
        }
        Ok(ExitCode::SUCCESS)
    }
}
