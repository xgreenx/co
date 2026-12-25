//! Every open task's plan given the column `after` at once: each table of rows without it gets it, filled from what its
//! rows said of their order, with the cells their leads gave by hand.

use std::cell::RefCell;

use co_core::{MANAGER, Refusal, TEAM_LEAD};
use co_store::task::{TaskFile, Tasks as _};
use co_store::{Given, Ordered, Plan, Ungiven};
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
    /// The plans it left as they are: a row given by hand that the plan lacks.
    pub left: Vec<Ungiven>,
}

impl Company<'_> {
    /// Gives each open task's plan the column `after`, as [`Plan::ordered`] makes it from the plan as it stands, with
    /// the rows of `given`; with `write`, all of them in one write under the store lock, so no plan moves between its
    /// read and its write; else nothing is written. For the manager and the team leads.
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
        // The text a plan gets; the plan as it stands where it gets none.
        let order = |task: &str, held: &str| -> String {
            let mine: Vec<Given> = given.iter().filter(|one| one.task == task).cloned().collect();
            let mut orders = orders.borrow_mut();
            match Plan::from(held).ordered(today, &mine) {
                Ok(Some((text, rows))) => {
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
                    orders.left.push(lacked);
                    held.to_owned()
                }
            }
        };
        match write {
            true => self.store.write(|write| {
                for task in &open {
                    write.replace(
                        task,
                        TaskFile::Plan,
                        |held| Ok::<_, CompanyError>(order(task, held)),
                        "after",
                    )?;
                }
                Ok::<_, CompanyError>(())
            })?,
            false => {
                for task in &open {
                    order(task, &self.store.text(task, TaskFile::Plan)?);
                }
            }
        }
        let mut orders = orders.into_inner();
        let elsewhere = given.iter().filter(|one| !open.contains(&one.task));
        orders.left.extend(elsewhere.map(|one| Ungiven {
            task: one.task.clone(),
            row: one.row.clone(),
        }));
        Ok(orders)
    }
}
