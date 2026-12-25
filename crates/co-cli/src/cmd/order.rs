//! `order`: the orders by which work is offered, printed for all and written by the manager.

use std::io::{self, Write as _};
use std::num::NonZeroUsize;

use clap::{ArgGroup, Args, Subcommand, ValueEnum};
use co_core::{Refusal, TaskId};
use co_messages::question::About;
use co_messages::queue::QueueCheck;
use co_review::order::{By, Sequence, Set};
use co_store::order::{Base, End, Subtask};
use co_store::store::Store;
use jiff::Timestamp;

use crate::cmd::msg::BodyFile;
use crate::{Checked, Company};

/// `co order [<task>]` and `co order set`.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct OrderArgs {
    /// the task whose open rows are printed in their order; without it, the open tasks
    pub task: Option<TaskId>,
    /// print the open rows of all tasks in the one order they are offered in
    #[arg(long, conflicts_with = "task")]
    pub all: bool,
    /// what else to do with an order
    #[command(subcommand)]
    pub command: Option<OrderCommand>,
}

/// `co order`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum OrderCommand {
    /// write a whole order, of the open tasks or of one task's open rows; what the list leaves out keeps its place behind
    /// the named ones; or one row's own place among the open rows of all tasks (manager)
    Set(SetArgs),
    /// take back the place that a row was set to among the open rows of all tasks (manager)
    Unset(UnsetArgs),
}

/// `co order set [<task>] --file <list> --base <n>` and `co order set <row> --at <place> --base <n>`.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("to").required(true))]
pub struct SetArgs {
    /// the task whose open rows are ordered, or with --at the row, such as T-0001/Menu; without it, the open tasks
    pub about: Option<About>,
    /// the list, one key a line, the first one first: T-0001 of a task, T-0001/Menu of a row; - for standard input
    #[arg(long, value_name = "path", group = "to")]
    pub file: Option<BodyFile>,
    /// the row's place among the open rows of all tasks, from 1; it stands there whatever the place of its task
    #[arg(long, value_name = "place", group = "to")]
    pub at: Option<NonZeroUsize>,
    /// the base of the order the list was made from, as `co order` printed it
    #[arg(long, value_name = "n")]
    pub base: Base,
}

/// `co order unset <row> --base <n>`.
#[derive(Debug, Args)]
pub struct UnsetArgs {
    /// the row, such as T-0001/Menu
    pub row: Subtask,
    /// the base that `co order --all` printed
    #[arg(long, value_name = "n")]
    pub base: Base,
}

impl OrderArgs {
    /// How the command meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        match self.command {
            None => QueueCheck::Read,
            Some(OrderCommand::Set(_) | OrderCommand::Unset(_)) => QueueCheck::Forward,
        }
    }

    /// Prints the order, or writes the one given and prints what the list did not name.
    pub fn run<C>(self, company: &Company<'_>, checked: &Checked<C>) -> Result<String, Refusal>
    where
        C: crate::Command,
    {
        match self.command {
            Some(OrderCommand::Set(set)) => Ok(set.write(company, company.store(checked)?)?.to_string()),
            Some(OrderCommand::Unset(UnsetArgs { row, base })) => {
                let mut co = company.acting(company.store(checked)?)?;
                Ok(co.unset_place(&row, base)?.to_string())
            }
            None => {
                let co = company.looking()?;
                let order = match &self.task {
                    Some(task) => co.row_order(task)?,
                    None if self.all => co.whole_order()?,
                    None => co.board_order()?,
                };
                let stages = match (&self.task, self.all) {
                    (None, false) => return Ok(order.to_string()),
                    (task, _) => company.stages(task.as_ref()),
                };
                // Each line of the answer is a row, so a program reads it: what is not known stands beside it.
                let untold = match &stages {
                    Err(why) => Some(why.to_string()),
                    Ok(stages) => stages
                        .failed
                        .as_ref()
                        .map(|why| format!("how far some rows are is not known: {why}"))
                        .into_iter()
                        .chain(
                            stages
                                .old(Timestamp::now())
                                .map(|old| format!("how far the rows are, {old}")),
                        )
                        .reduce(|one, other| format!("{one}; {other}")),
                };
                if let Some(why) = untold {
                    writeln!(io::stderr(), "co order: {why}").ok();
                }
                let rows = stages.map(|stages| stages.rows).unwrap_or_default();
                let with = |(key, by, about): (String, By, String)| {
                    let stands = key.parse::<Subtask>().ok().and_then(|row| rows.get(&row));
                    let about = match stands {
                        Some(stands) if self.all => format!("{about} [{}]", stands.stage),
                        Some(stands) => format!("{about} [{stands}]"),
                        None => about,
                    };
                    (key, by, about)
                };
                let lines = order.lines.into_iter().map(with).collect();
                Ok(Sequence { lines, ..order }.to_string())
            }
        }
    }
}

impl SetArgs {
    fn write(self, company: &Company<'_>, store: &Store) -> Result<Set, Refusal> {
        let list = self.file.as_ref().map(BodyFile::read).transpose()?.unwrap_or_default();
        let mut co = company.acting(store)?;
        Ok(match (self.about, self.at) {
            (Some(About { task, row: Some(row) }), Some(place)) => {
                let row = row.to_string();
                co.set_place(&Subtask { task, row }, place, self.base)?
            }
            (Some(About { task, row: None }), None) => co.order_rows(&task, &list, self.base)?,
            (None, None) => co.order_board(&list, self.base)?,
            (_, Some(_)) => {
                return Err(Refusal::new(
                    "--at sets the place of one row: name it, such as T-0001/Menu",
                ));
            }
            (Some(about), None) => {
                return Err(Refusal::new(format!(
                    "{about} is one row: --at sets its place, and --file orders the open tasks or the rows of one"
                )));
            }
        })
    }
}

/// `co task move <task or row> <now or later>`.
#[derive(Debug, Args)]
pub struct MoveArgs {
    /// the task, or a row of it, such as T-0001/Menu
    pub about: About,
    /// now puts it first, later last; any other place takes `co order set`
    pub to: To,
}

/// Where a move puts a task or a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum To {
    /// First.
    Now,
    /// Last.
    Later,
}

impl From<To> for End {
    fn from(to: To) -> End {
        match to {
            To::Now => End::First,
            To::Later => End::Last,
        }
    }
}

impl MoveArgs {
    /// Writes the move through `store` as the caller's, refused unless it runs as a manager; what it says of it.
    pub fn write(self, company: &Company<'_>, store: &Store) -> Result<String, Refusal> {
        let mut co = company.acting(store)?;
        let About { task, row } = self.about.clone();
        match row {
            Some(row) => {
                let row = row.to_string();
                co.place_row(&Subtask { task, row }, self.to.into())?;
            }
            None => co.place(&task, self.to.into())?,
        }
        let place = match self.to {
            To::Now => "first",
            To::Later => "last",
        };
        Ok(format!("{} is {place} now\n", self.about))
    }
}
