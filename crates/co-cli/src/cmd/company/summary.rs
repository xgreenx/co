//! `co summary`: how far an action is, such as the work on a plan row or a review, by whoever was at it last.

use std::{
    process::ExitCode,
    str::FromStr,
};

use clap::Args;
use co_core::{
    ChangeName,
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::summary::SummaryOf;
use co_store::action::{
    Act,
    Action,
    Endings,
    NamedAction,
    NamedActionError,
};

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

/// Print the newest summary of a row or a review, or write one of yours: what is done and where, what is left with the next
/// step first, what was tried and failed, what you promised, and every limit that holds for it. Whoever goes on with it reads
/// it, you in your next conversation included.
#[derive(Debug, Args)]
pub struct SummaryArgs {
    /// The task, with the row behind it; or a row, T-0001/Menu, a review, https://github.com/acme/shop/pull/7#developer, or the
    /// key that `co action` prints.
    of: Of,
    /// The row's short name, the first word of its first cell.
    row: Option<String>,
    /// The summary, which takes the place of the one before; - reads standard input.
    #[arg(long)]
    body_file: Option<BodyFile>,
}

/// What a summary is of, as its first word names it.
#[derive(Clone, Debug)]
enum Of {
    /// A row of this task, which the next word names.
    Task(TaskId),
    Action(NamedAction),
}

impl FromStr for Of {
    type Err = NamedActionError;

    fn from_str(text: &str) -> Result<Of, NamedActionError> {
        match text.parse() {
            Ok(task) => Ok(Of::Task(task)),
            Err(_) => text.parse().map(Of::Action),
        }
    }
}

impl SummaryArgs {
    /// Prints or writes that of the row `named` of `id`.
    fn of_row(
        ctx: &mut Context<'_>,
        checked: &Checked<Self>,
        (id, named): (&TaskId, &str),
        body: Option<BodyFile>,
    ) -> Result<(), Refusal> {
        let place = &ctx.company;
        let Some(body) = body else {
            place.lets_read("co summary", id)?;
            let said = SummaryOf::read(&**place.reader()?, id, named)?;
            return ctx.out.print(format_args!("{said}\n"));
        };
        let text = body.read()?;
        let mut co = place.acting(place.store(checked)?)?;
        let row = co.sum_up(id, named, &text)?;
        ctx.out.print(format_args!("{row}: its summary stands.\n"))
    }

    /// The same of `named`.
    fn of_action(
        ctx: &mut Context<'_>,
        checked: &Checked<Self>,
        named: NamedAction,
        body: Option<BodyFile>,
    ) -> Result<(), Refusal> {
        let place = &ctx.company;
        let reader = place.reader()?;
        let action = match named {
            NamedAction::Key(Action {
                act: Act::Work(row),
                ..
            })
            | NamedAction::Row(row) => {
                return SummaryArgs::of_row(ctx, checked, (&row.task, &row.row), body);
            }
            NamedAction::Key(action) => Endings::of(reader).shown(&action)?,
        };
        let Some(body) = body else {
            if let Some(task) = action.task(reader)? {
                place.lets_read("co summary", &task.id.parse()?)?;
            }
            let said = SummaryOf::of_action(reader, &action)?;
            let said = said.ok_or_else(|| {
                Refusal::new(format!("nobody wrote a summary of {action}."))
            })?;
            return ctx.out.print(format_args!("{said}\n"));
        };
        let text = body.read()?;
        let mut co = place.acting(place.store(checked)?)?;
        co.sum_up_action(&action, &text)?;
        ctx.out
            .print(format_args!("{action}: its summary stands.\n"))
    }
}

impl Command for SummaryArgs {
    fn queue(&self) -> QueueCheck {
        match self.body_file {
            Some(_) => QueueCheck::Forward,
            None => QueueCheck::Read,
        }
    }

    fn about(&self) -> Option<About> {
        match &self.of {
            Of::Task(id) => Some(About::default().rows(&self.row).within(id)),
            Of::Action(
                NamedAction::Row(row)
                | NamedAction::Key(Action {
                    act: Act::Work(row),
                    ..
                }),
            ) => Some(About::default().rows([&row.row]).within(&row.task)),
            Of::Action(NamedAction::Key(Action {
                act:
                    Act::Review {
                        change: ChangeName::PullRequest(pr),
                        ..
                    }
                    | Act::Cover(ChangeName::PullRequest(pr)),
                ..
            })) => Some(About::requests([pr])),
            Of::Action(NamedAction::Key(_)) => None,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match (self.of, self.row) {
            (Of::Task(id), Some(row)) => {
                SummaryArgs::of_row(ctx, &checked, (&id, &row), self.body_file)?;
            }
            (Of::Action(named), None) => {
                SummaryArgs::of_action(ctx, &checked, named, self.body_file)?;
            }
            (Of::Task(id), None) => {
                return Err(Refusal::new(format!("name the row of {id} too.")));
            }
            (Of::Action(named), Some(row)) => {
                return Err(Refusal::new(format!(
                    "{named} names all of it: leave out `{row}`."
                )));
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
