//! The last look at a plan row whose work is merged: a member who did not build it takes it, and says that it works, that
//! it does not, or what it still waits for.

use std::collections::BTreeMap;

use co_core::{
    Finished,
    Found,
    Left,
    LookEnded,
    LookTaken,
    LookWaits,
    MANAGER,
    PartEnd,
    Refusal,
    TEAM_LEAD,
    TaskId,
    WATCHER,
};
use co_store::{
    OwnerCell,
    Row,
    Waits,
    roster::Roster,
    store::Write,
    task::{
        LastLook,
        Task,
        Tasks as _,
    },
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    finish::{
        Closed,
        RowEnd,
    },
};

/// What a look came to.
#[derive(Debug)]
pub enum Settled {
    /// It works: the row is over.
    Closed(Box<Closed>),
    /// It does not: the row is free again, before all others.
    Freed {
        /// Its task.
        task: Box<Task>,
        /// The row as it reads now.
        row: Box<Row>,
    },
}

impl Company<'_> {
    /// The row of `task` that `named` gives by the first words of its label, with the open look at it.
    fn looked<'t>(
        &self,
        write: &Write<'_>,
        task_id: &TaskId,
        task: &'t Task,
        named: &str,
    ) -> Result<(Row, &'t LastLook), CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
        let look = task.look_at(row.id()).ok_or_else(|| {
            Refusal::new(format!("no look at row {} of {task_id} is open.", row.id()))
        })?;
        Ok((row, look))
    }

    /// This session's member and its name, as `task` and `staff` know it.
    fn looker(&self, task: &Task, staff: &Roster) -> (String, String) {
        let own = self.member_of(task, staff).unwrap_or(&self.session.id);
        (own.to_owned(), task.name_of(own, staff).to_owned())
    }

    /// Refuses this session a word on `look` at `row`: its holder says what it saw, or a lead that did not build the row,
    /// or the program that ran what shows it.
    fn may_say(
        &self,
        task: &Task,
        staff: &Roster,
        row: &Row,
        look: &LastLook,
    ) -> Result<(), Refusal> {
        let (own, name) = self.looker(task, staff);
        let built = task.take_of(row).is_some_and(|take| take.name == name);
        let holds = look.holder.as_ref().is_some_and(|one| one.member == own);
        let leads = !built && matches!(self.role(task, staff), Some(TEAM_LEAD | MANAGER));
        if holds || leads || own == WATCHER {
            return Ok(());
        }
        let (task, row) = (&task.id, row.id());
        Err(Refusal::new(match &look.holder {
            Some(holder) => {
                format!("{} has the look at row {row} of {task}.", holder.name)
            }
            None => format!(
                "nobody has the look at row {row} of {task} yet: `co look take {task} {row}` first."
            ),
        }))
    }

    /// Takes the look at the row that `named` gives, for this session's member: never for who built the row, nor from a
    /// member of the staff that has it.
    pub fn take_look(
        &mut self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<(Task, Row), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let staff = self.staff()?;
            let (row, look) = self.looked(write, task_id, &task, named)?;
            let (own, name) = self.looker(&task, &staff);
            if staff.member(&name).is_none() {
                return Err(Refusal::new(
                    "a member of the staff takes a look, and this session is none.",
                )
                .into());
            }
            if task.take_of(&row).is_some_and(|take| take.name == name) {
                return Err(Refusal::new(format!(
                    "you built row {} of {task_id}: somebody else looks whether it works.",
                    row.id()
                ))
                .into());
            }
            let other = look.holder.as_ref().filter(|one| one.member != own);
            if let Some(holder) = other.filter(|one| staff.member(&one.name).is_some()) {
                return Err(Refusal::new(format!(
                    "{} has the look at row {} of {task_id} since {}.",
                    holder.name,
                    row.id(),
                    holder.at
                ))
                .into());
            }
            let taken = LookTaken {
                row: row.id().to_owned(),
                name,
            };
            let task = self.append(write, task_id.as_str(), taken.into(), None)?;
            Ok((task, row))
        })
    }

    /// Notes that the look at the row that `named` gives waits `on` something that has not happened yet. Its holder keeps
    /// it.
    pub fn look_waits(
        &mut self,
        task_id: &TaskId,
        named: &str,
        on: &str,
    ) -> Result<(Task, Row), CompanyError> {
        let on = Company::worded(on, "say what the look waits for.")?;
        self.clean(on)?;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let (row, look) = self.looked(write, task_id, &task, named)?;
            self.may_say(&task, &*self.staff()?, &row, look)?;
            let waits = LookWaits {
                row: row.id().to_owned(),
                on: on.to_owned(),
            };
            let task = self.append(write, task_id.as_str(), waits.into(), None)?;
            Ok((task, row))
        })
    }

    /// Ends the look at the row that `named` gives by what was `found`, in one write with the row: one that works is over,
    /// and one that does not is free for its role again, with the finding for whoever takes it.
    pub fn settle_look(
        &mut self,
        task_id: &TaskId,
        named: &str,
        found: Found,
    ) -> Result<Settled, CompanyError> {
        let (Found::Works(text) | Found::Fails(text)) = &found;
        let said = Company::worded(text, "say what the look showed.")?.to_owned();
        self.clean(&said)?;
        let store = self.store;
        let questions = self.questions_of(&store.tasks()?.tasks)?;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let staff = self.staff()?;
            let (row, look) = self.looked(write, task_id, &task, named)?;
            self.may_say(&task, &staff, &row, look)?;
            let results: Vec<String> =
                look.requests.iter().map(ToString::to_string).collect();
            let ended = LookEnded {
                row: row.id().to_owned(),
                found: found.clone(),
            };
            if !found.fails() {
                let before =
                    Waits::of(&write.tasks()?.tasks, |id| write.plan(id), &questions)?;
                self.append(write, task_id.as_str(), ended.into(), None)?;
                let parts = row.sentences().into_iter();
                let finished = Finished {
                    row: row.id().to_owned(),
                    results,
                    dropped: None,
                    seen: Some(said),
                    parts: parts.map(|says| PartEnd { says, row: None }).collect(),
                    met: Vec::new(),
                };
                let (_, by) = self.looker(&task, &staff);
                let end = RowEnd {
                    row,
                    by: &by,
                    finished,
                    before: &before,
                    questions,
                };
                let closed = self.end_row(write, task_id, end)?;
                return Ok(Settled::Closed(Box::new(closed)));
            }
            let builder = task.take_of(&row).map(|take| take.name.clone());
            let Some(builder) = builder else {
                return Err(Refusal::new(format!(
                    "nobody took row {} of {task_id}, so a {TEAM_LEAD} opens it again.",
                    row.id()
                ))
                .into());
            };
            // One that is meant for that member alone stays so; any other is offered to its role.
            let alone = row.took(&builder).is_some_and(|was| {
                matches!(OwnerCell::try_from(was), Ok(OwnerCell::Only(_)))
            });
            let left = Left {
                name: builder,
                row: row.label,
                waits: Vec::new(),
                branch: None,
                done: results.join(", "),
                left: said.clone(),
                tried: String::new(),
                known: String::new(),
                changes: String::new(),
                because: None,
                back: (!alone).then_some(said),
                handed_on: BTreeMap::new(),
            };
            self.append(write, task_id.as_str(), ended.into(), None)?;
            let (task, row) = self.let_go(write, task_id, left)?;
            Ok(Settled::Freed {
                task: Box::new(task),
                row: Box::new(row),
            })
        })
    }

    /// `text` without the space around it, refused with `why` where nothing is left.
    fn worded<'t>(text: &'t str, why: &str) -> Result<&'t str, Refusal> {
        Some(text.trim())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| Refusal::new(why))
    }
}
