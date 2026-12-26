//! The last look at a plan row whose work is merged: a member who did not build it takes it, and says that it works, that
//! it does not, or what it still waits for.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Finished,
    Found,
    Left,
    LookEnded,
    LookGiven,
    LookLater,
    LookOpened,
    LookTaken,
    LookWaits,
    MANAGER,
    PartEnd,
    PullRequestRef,
    Refusal,
    SeenOnce,
    TEAM_LEAD,
    TaskId,
    WATCHER,
};
use co_store::{
    OwnerCell,
    Row,
    Waits,
    order::Subtask,
    roster::{
        Member,
        Roster,
    },
    store::Write,
    task::{
        LastLook,
        Looker,
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::{
    company::{
        Company,
        CompanyError,
    },
    finish::{
        Closed,
        Requests,
        RowEnd,
        open_first,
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
        let look = task.open_look(row.id()).ok_or_else(|| {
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
        let built = task.built_by(row, &own, &name);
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

    /// Takes the look at the row that `named` gives, for this session's member: never for one that ever took the row, nor
    /// from a member of the staff that has it, nor where a person or the owner's hold stops the row.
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
            if task.built_by(&row, &own, &name) {
                return Err(Refusal::new(format!(
                    "you built row {} of {task_id} or a part of it: somebody else looks whether it works.",
                    row.id()
                ))
                .into());
            }
            if let Some(hold) = staff.hold.as_ref().filter(|hold| hold.stops(&task, &row)) {
                return Err(Refusal::of(hold).into());
            }
            if let Some(state) = row.on_hold() {
                return Err(Refusal::new(format!(
                    "row {} of {task_id} is {state}: nobody looks at it meanwhile.",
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

    /// Why nobody takes `row` of `task` or lets go of it now: its last look is open, and only that look ends it or frees
    /// it.
    pub(crate) fn held_by_look(task: &Task, row: &Row) -> Option<Refusal> {
        task.open_look(row.id())?;
        let (task, row) = (&task.id, row.id());
        Some(Refusal::new(format!(
            "row {row} of {task} is merged, and somebody looks whether it works: `co look take {task} {row}` makes that look \
             yours, unless you built the row."
        )))
    }

    /// Opens the look that `opened` tells, unless the log had one about the same merges since it was worked out.
    pub fn open_look(
        &mut self,
        task_id: &TaskId,
        opened: LookOpened,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            if let Some(opened) = task.opens_look(&opened.row, opened.requests.clone()) {
                self.append(write, task_id.as_str(), opened.into(), None)?;
            }
            Ok(())
        })
    }

    /// Notes that more `comes` in the row that `named` gives, as its builder says: nobody looks at what is merged of it
    /// before the next merge. Refused where somebody has the look already.
    pub fn look_later(
        &mut self,
        task_id: &TaskId,
        named: &str,
        comes: &str,
    ) -> Result<(Task, Row), CompanyError> {
        let comes = Company::worded(comes, "say what comes.")?;
        self.clean(comes)?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            let (_, name) = self.looker(&task, &*self.staff()?);
            if task.take_of(&row).is_none_or(|take| take.name != name) {
                return Err(Refusal::new(format!(
                    "only who built row {} of {task_id} says what is still to come there.",
                    row.id()
                ))
                .into());
            }
            let look = task.open_look(row.id());
            if let Some(holder) = look.and_then(|look| look.holder.as_ref()) {
                return Err(Refusal::new(format!(
                    "{} has the look at row {} of {task_id} already: tell them what comes.",
                    holder.name,
                    row.id()
                ))
                .into());
            }
            let merged = task.merged_rows(None);
            let Some(merged) = merged.get(row.id()) else {
                return Err(Refusal::new(format!(
                    "row {} of {task_id} has an open request or no merged one, so nobody looks at it yet.",
                    row.id()
                ))
                .into());
            };
            let later = LookLater {
                row: row.id().to_owned(),
                requests: merged.iter().map(|(pr, _)| (*pr).clone()).collect::<BTreeSet<_>>(),
                comes: comes.to_owned(),
            };
            let task = self.append(write, task_id.as_str(), later.into(), None)?;
            Ok((task, row))
        })
    }

    /// Notes that the look at the row that `named` gives waits `on` something that can be `seen` later, and frees its holder:
    /// the watcher gives it to a member at rest then. Refused for a moment that passed.
    pub fn look_waits(
        &mut self,
        task_id: &TaskId,
        named: &str,
        on: &str,
        seen: SeenOnce,
    ) -> Result<(Task, Row), CompanyError> {
        let on = Company::worded(on, "say what the look waits for.")?;
        self.clean(on)?;
        match &seen {
            SeenOnce::At(at) if Timestamp::from(*at) <= self.store.now() => {
                return Err(Refusal::new(format!(
                    "{at} has passed: look now, or say when it can be seen."
                ))
                .into());
            }
            SeenOnce::At(_) => {}
            SeenOnce::Event(event) => {
                self.clean(Company::worded(event, "say what has to happen.")?)?;
            }
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let (row, look) = self.looked(write, task_id, &task, named)?;
            self.may_say(&task, &*self.staff()?, &row, look)?;
            let waits = LookWaits {
                row: row.id().to_owned(),
                on: on.to_owned(),
                seen: Some(seen.clone()),
            };
            let task = self.append(write, task_id.as_str(), waits.into(), None)?;
            Ok((task, row))
        })
    }

    /// Gives the look at `row` to `member`, a member of the staff that never took the row, in place of `from`, who had it
    /// until now; none where nobody had. Refused where that is no longer so.
    pub fn give_look(
        &mut self,
        task_id: &TaskId,
        row: &str,
        member: &Member,
        from: Option<&Looker>,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let staff = self.staff()?;
            let (row, look) = self.looked(write, task_id, &task, row)?;
            let holder = look.holder.as_ref();
            let holder = holder.filter(|one| staff.member(&one.name).is_some());
            let built = task.built_by(&row, &member.session, &member.name);
            if holder != from || built || staff.by_session(&member.session).is_none() {
                return Err(Refusal::new(format!(
                    "the look at row {} of {task_id} is no longer for {}.",
                    row.id(),
                    member.name
                ))
                .into());
            }
            let given = LookGiven {
                row: row.id().to_owned(),
                member: member.session.clone(),
                name: member.name.clone(),
            };
            self.append(write, task_id.as_str(), given.into(), None)?;
            Ok(())
        })
    }

    /// Gives `member` of `staff` the first of the `free` looks, which nobody had a moment ago, that is for it; whether there
    /// was one. None for a member with a row to work on or a look, or whose next conversation begins empty.
    pub fn look_at_rest(
        &mut self,
        member: &Member,
        staff: &Roster,
        free: &[Subtask],
    ) -> Result<bool, CompanyError> {
        let fresh = self.awaiting_fresh(staff, Some(&member.session))?;
        let busy = self.members_now(staff)?.busy;
        if !fresh.is_empty() || busy.contains_key(&member.session) {
            return Ok(false);
        }
        // One that it built, or that somebody has by now, is refused.
        Ok(free.iter().any(|Subtask { task, row }| {
            let given = self.give_look(task, row, member, None);
            given
                .inspect_err(
                    |why| tracing::debug!(%task, row, %why, "co-review: a look goes to another member"),
                )
                .is_ok()
        }))
    }

    /// Ends the look at the row that `named` gives by what was `found`, in one write with the row: one that works is over
    /// once none of its requests is open, and one that does not is free for its role again, with the finding for whoever
    /// takes it.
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
            // One may have merged since the look opened. While another is open, the row is not among the merged ones.
            let results: Vec<String> = match task.merged_rows(None).get(row.id()) {
                Some(merged) => merged.iter().map(|(pr, _)| pr.to_string()).collect(),
                None => look.requests.iter().map(ToString::to_string).collect(),
            };
            let ended = LookEnded {
                row: row.id().to_owned(),
                found: found.clone(),
            };
            if !found.fails() {
                let requests = Requests {
                    task: &task,
                    row: &row,
                    owner: "",
                };
                let open: Vec<PullRequestRef> = requests.open(false).cloned().collect();
                if !open.is_empty() {
                    let why = open_first(task_id.as_str(), row.id(), &open);
                    return Err(Refusal::new(why).into());
                }
                let before =
                    Waits::of(&write.tasks()?.tasks, |id| write.plan(id), &questions)?;
                self.append(write, task_id.as_str(), ended.into(), None)?;
                let parts = row.sentences().into_iter();
                let finished = Finished {
                    row: row.id().to_owned(),
                    results,
                    dropped: None,
                    seen: Some(said.clone()),
                    parts: parts.map(|says| PartEnd { says, row: None }).collect(),
                    met: Vec::new(),
                };
                let (_, by) = self.looker(&task, &staff);
                let end = RowEnd {
                    row,
                    by: &by,
                    finished,
                    before: &before,
                    questions: questions.clone(),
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
                back: (!alone).then(|| said.clone()),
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
