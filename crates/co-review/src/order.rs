//! Every open task's plan given the columns `after` and `points` at once: `after` filled from what the rows said of
//! their order, with the cells their leads gave by hand, `points` empty.

use std::cell::RefCell;

use co_core::{MANAGER, Refusal, TEAM_LEAD};
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Given, Ordered, Plan, Typed, Ungiven};
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};
use crate::plan::{HandFile, Planned};

/// One plan given the column `after`: its texts and what each of its rows became.
#[derive(Debug)]
pub struct Order {
    /// The plan's task.
    pub task: String,
    /// Its texts before and after.
    pub planned: Planned,
    /// Its rows.
    pub rows: Vec<Ordered>,
}

/// What a run over the open plans did.
#[derive(Debug, Default)]
pub struct Orders {
    /// The plans it gave the column, or would give it in a trial.
    pub ordered: Vec<Order>,
    /// The plans it left as they are, and why.
    pub left: Vec<Left>,
}

/// Why a run leaves a plan as it is.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Left {
    /// A row given by hand that the plan lacks.
    #[error("{0}: its plan is left as it is")]
    Lacked(#[from] Ungiven),
    /// Rows whose new lines say what only `co` may, as a hand write of the plan is refused for.
    #[error(
        "{task}: its plan is left as it is, since a row says what only `co` may.\n{}",
        .typed.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
    )]
    Typed {
        /// The plan's task.
        task: String,
        /// Each such row.
        typed: Vec<Typed>,
    },
}

impl Company<'_> {
    /// Gives each open task's plan the columns `after` and `points`, as [`Plan::ordered`] makes it from the plan as it stands, with
    /// the rows of `given`; with `write`, all of them in one write under the store lock, so no plan moves between its
    /// read and its write; else nothing is written. A new plan that [`Plan::typed`] refuses, as it refuses a hand
    /// write, is left as it stands. For the manager and the team leads.
    pub fn order(&self, given: &[Given], write: bool) -> Result<Orders, CompanyError> {
        let staff = self.staff()?;
        let member = self.standing(&staff)?;
        if ![MANAGER, TEAM_LEAD].contains(&member.role.as_str()) {
            return Err(Refusal::new(format!(
                "the plans of all open tasks are the manager's and the team leads'; {} is {}.",
                member.name, member.role
            ))
            .into());
        }
        let today = self.store.now().to_zoned(TimeZone::UTC).date();
        let tasks = self.store.tasks()?.tasks;
        let open: Vec<String> = tasks
            .iter()
            .filter(|task| task.open())
            .map(|task| task.id.clone())
            .collect();
        let orders = RefCell::new(Orders::default());
        // A missing plan reads as an empty text, so each fault here is one of the store.
        let others = |id: &str| {
            let text = self.store.as_ref().text(id, TaskFile::Plan)?;
            Ok::<_, CompanyError>(Plan::from(text.as_str()))
        };
        // The text a plan gets; the plan as it stands where it gets none.
        let order = |task: &str, held: &str| -> Result<String, CompanyError> {
            let mine: Vec<Given> = given.iter().filter(|one| one.task == task).cloned().collect();
            let mut orders = orders.borrow_mut();
            Ok(match Plan::from(held).ordered(today, &mine) {
                Ok(Some((text, rows))) => {
                    let typed = Plan::from(text.as_str()).typed(&Plan::from(held), task, &others)?;
                    if !typed.is_empty() {
                        orders.left.push(Left::Typed {
                            task: task.to_owned(),
                            typed,
                        });
                        return Ok(held.to_owned());
                    }
                    let planned = Planned {
                        file: HandFile::Plan,
                        before: held.to_owned(),
                        after: text.clone(),
                    };
                    orders.ordered.push(Order {
                        task: task.to_owned(),
                        planned,
                        rows,
                    });
                    text
                }
                Ok(None) => held.to_owned(),
                Err(lacked) => {
                    orders.left.push(lacked.into());
                    held.to_owned()
                }
            })
        };
        match write {
            true => self.store.write(|write| {
                for task in &open {
                    write.replace(task, TaskFile::Plan, |held| order(task, held), "after")?;
                }
                Ok::<_, CompanyError>(())
            })?,
            false => {
                for task in &open {
                    order(task, &self.store.text(task, TaskFile::Plan)?)?;
                }
            }
        }
        let mut orders = orders.into_inner();
        let elsewhere = given.iter().filter(|one| !open.contains(&one.task));
        orders.left.extend(elsewhere.map(|one| {
            Left::from(Ungiven {
                task: one.task.clone(),
                row: one.row.clone(),
            })
        }));
        Ok(orders)
    }
}
