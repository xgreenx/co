//! `order`: the orders by which work is offered, printed for all and written by the manager.

use std::str::FromStr;

use clap::{Args, Subcommand, ValueEnum};
use co_core::{Refusal, Refuses, TaskId};
use co_messages::question::About;
use co_messages::queue::QueueCheck;
use co_review::order::Set;
use co_store::order::{Base, End, Subtask};
use co_store::store::Store;

use crate::cmd::msg::BodyFile;
use crate::{Checked, Company};

/// `co order [<task>]` and `co order set`.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct OrderArgs {
    /// the task whose open rows are printed in their order; without it, the open tasks
    pub task: Option<TaskId>,
    /// what else to do with an order
    #[command(subcommand)]
    pub command: Option<OrderCommand>,
}

/// `co order`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum OrderCommand {
    /// write a whole order, of the open tasks or of one task's open rows; what the list leaves out keeps its place behind
    /// the named ones (manager)
    Set(SetArgs),
}

/// `co order set [<task>] --file <list> --base <n>`.
#[derive(Debug, Args)]
pub struct SetArgs {
    /// the task whose open rows are ordered; without it, the open tasks
    pub task: Option<TaskId>,
    /// the list, one key a line, the first one first: T-0001 of a task, T-0001/Menu of a row; - for standard input
    #[arg(long, value_name = "path")]
    pub file: BodyFile,
    /// the base of the order the list was made from, as `co order` printed it
    #[arg(long, value_name = "n")]
    pub base: Base,
}

impl OrderArgs {
    /// How the command meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        match self.command {
            None => QueueCheck::Read,
            Some(OrderCommand::Set(_)) => QueueCheck::Forward,
        }
    }

    /// Prints the order, or writes the one given and prints what the list did not name.
    pub fn run<C>(self, company: &Company<'_>, checked: &Checked<C>) -> Result<String, Refusal>
    where
        C: crate::Command,
    {
        match self.command {
            Some(OrderCommand::Set(set)) => Ok(set.write(company, company.store(checked)?)?.to_string()),
            None => {
                let co = company.looking()?;
                let order = match &self.task {
                    Some(task) => co.row_order(task)?,
                    None => co.board_order()?,
                };
                Ok(order.to_string())
            }
        }
    }
}

impl SetArgs {
    fn write(self, company: &Company<'_>, store: &Store) -> Result<Set, Refusal> {
        let text = self.file.read()?;
        let mut co = company.acting(store)?;
        Ok(match &self.task {
            Some(task) => co.order_rows(task, keys::<Subtask>(&text)?, self.base)?,
            None => co.order_board(keys::<TaskId>(&text)?, self.base)?,
        })
    }
}

/// The keys of a list, one a line, blank lines left out; refused whole, with every line that is none.
fn keys<K>(text: &str) -> Result<Vec<K>, Refusal>
where
    K: FromStr<Err: Refuses>,
{
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let (mut keys, mut wrong) = (Vec::new(), Vec::new());
    for line in lines {
        match line.parse() {
            Ok(key) => keys.push(key),
            Err(error) => wrong.push(error.to_string()),
        }
    }
    match wrong.is_empty() {
        true => Ok(keys),
        false => Err(Refusal::new(format!("the order stays as it was: {}", wrong.join("; ")))),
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
