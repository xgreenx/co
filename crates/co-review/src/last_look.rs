//! The last look at a plan row whose work is merged: a member who did not build it takes it, and says that it works, that
//! it does not, or what it still waits for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    ChangeName,
    Finished,
    Found,
    Left,
    LookEnded,
    LookGiven,
    LookLater,
    LookOpened,
    LookTaken,
    LookWaits,
    NamesChange as _,
    PartEnd,
    PrLook,
    PullRequestRef,
    Refusal,
    SeenOnce,
    Stored,
    TaskId,
    WATCHER,
};
use co_ledger::Reminders;
use co_store::{
    OwnerCell,
    Row,
    Waits,
    order::Subtask,
    roster::{
        Member,
        Roster,
    },
    store::{
        ReadStore,
        Write,
    },
    task::{
        LastLook,
        Looker,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};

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

mod parts;
use parts::Parts;
pub use parts::{
    Saw,
    SeenPart,
    SeenPartError,
};

/// The longest that a look waits before somebody looks whether it waits still.
const LONGEST: SignedDuration = SignedDuration::from_hours(7 * 24);

/// What a member hears of a row that is done at its last merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndWord {
    /// The member's session.
    pub member: String,
    /// The words.
    pub text: String,
}

/// A row that ended with the requests of another, which built it too.
#[derive(Debug)]
pub struct BuiltBeside {
    /// The row.
    pub row: Subtask,
    /// The names of the members it was meant for, whom nobody took it from.
    pub meant: Vec<String>,
    /// How it ended.
    pub closed: Closed,
}

/// What a look goes on for.
#[derive(Clone, Debug)]
pub struct Rest<'r> {
    /// What it waits for.
    pub on: &'r str,
    /// When that can be seen.
    pub seen: SeenOnce,
    /// What other parts of the row showed already.
    pub shown: &'r [SeenPart],
}

/// What a look came to.
#[derive(Debug)]
pub enum Settled {
    /// It works: the row is over.
    Closed(Box<Closed>),
    /// It works, and the row was done at its last merge.
    Seen {
        /// The row.
        row: Box<Row>,
    },
    /// It does not: the row is free again, before all others.
    Freed {
        /// Its task.
        task: Box<Task>,
        /// The row as it reads now.
        row: Box<Row>,
    },
    /// It does not, and its task is closed, so nobody can take it there.
    Broken {
        /// The row.
        row: Box<Row>,
    },
}

/// An open look, as the queue of the looks tells it.
#[derive(Debug)]
struct OpenLook {
    /// The row.
    row: Subtask,
    /// Who has it, and what it waits for.
    look: LastLook,
    /// How to see the row live, in its builder's words.
    sight: Option<PrLook>,
    /// The day before which nobody looks, as a member set it.
    from: Option<Date>,
}

/// The queue of the last looks: each open one, the oldest first.
#[derive(Debug)]
pub struct OpenLooks {
    looks: Vec<OpenLook>,
    /// How many more are at tasks whose texts stay with their members.
    kept: usize,
}

impl OpenLooks {
    /// Those of all tasks in `store`; of a task whose texts are `closed`, how many alone.
    pub fn of(
        store: &ReadStore,
        closed: impl Fn(&Task) -> bool,
    ) -> Result<OpenLooks, CompanyError> {
        let reminders = Reminders::of(store)?;
        let days: BTreeMap<&Subtask, Date> = reminders
            .looks()
            .into_iter()
            .map(|(reminder, look)| (&look.row, reminder.due.date()))
            .collect();
        let mut open = OpenLooks {
            looks: Vec::new(),
            kept: 0,
        };
        for task in store.tasks()?.tasks {
            let rows: Vec<&str> = task.looked_rows().collect();
            if closed(&task) {
                open.kept += rows.len();
                continue;
            }
            for row in rows {
                let (Some(look), Ok(id)) = (task.open_look(row), task.id.parse()) else {
                    continue;
                };
                let of = Subtask {
                    task: id,
                    row: row.to_owned(),
                };
                open.looks.push(OpenLook {
                    look: look.clone(),
                    sight: task.look_of(row).cloned(),
                    from: days.get(&of).copied(),
                    row: of,
                });
            }
        }
        open.looks.sort_by_key(|one| one.look.opened);
        Ok(open)
    }
}

impl fmt::Display for OpenLooks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.looks.len() {
            0 => writeln!(f, "No look is open.")?,
            1 => writeln!(f, "1 look is open:")?,
            many => writeln!(f, "{many} looks are open, the oldest first:")?,
        }
        for one in &self.looks {
            write!(f, "- {}, since {}: ", one.row, one.look.opened)?;
            match &one.look.holder {
                Some(holder) => write!(f, "{} has it since {}", holder.name, holder.at)?,
                None => {
                    let Subtask { task, row } = &one.row;
                    write!(f, "free, `co look take {task} {row}`")?;
                }
            }
            if let Some(on) = &one.look.waits {
                write!(f, "; it waits for: {on}")?;
            }
            if !one.look.seen.is_empty() {
                write!(f, "; {} of its parts were seen", one.look.seen.len())?;
            }
            if let Some(day) = one.from {
                write!(f, "; not before {day}")?;
            }
            writeln!(f)?;
            if let Some(sight) = &one.sight {
                writeln!(f, "  See it: {}. It shows: {}", sight.how, sight.shows)?;
            }
        }
        match self.kept {
            0 => Ok(()),
            kept => writeln!(
                f,
                "{kept} more at tasks whose texts stay with their members."
            ),
        }
    }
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

    /// Refuses a look at `row` of `task` that the owner's stop holds, or a person where the row is not done.
    fn seen_now(
        id: &TaskId,
        task: &Task,
        staff: &Roster,
        row: &Row,
    ) -> Result<(), CompanyError> {
        if let Some(hold) = staff.hold.as_ref().filter(|hold| hold.stops(task, row)) {
            return Err(Refusal::of(hold).into());
        }
        if let Some(state) = row.on_hold().filter(|_| !row.ended()) {
            return Err(Refusal::new(format!(
                "row {} of {id} is {state}: nobody looks at it meanwhile.",
                row.id()
            ))
            .into());
        }
        Ok(())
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
        let leads = !built && self.leads(task, staff);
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
            Company::seen_now(task_id, &task, &staff, &row)?;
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

    /// Ends the row whose requests are all merged, as `opened` tells, and opens its look beside it, in one write: each only
    /// where that is still to do. A row whose table has no `state` column ends with its look. Answers what the members hear of the
    /// end, none where this ended nothing.
    pub fn end_merged(
        &mut self,
        task_id: &TaskId,
        opened: LookOpened,
    ) -> Result<Vec<EndWord>, CompanyError> {
        match self.end_by_merges(task_id, &opened, None)? {
            Some(closed) => self.end_words(task_id, &opened, &closed),
            None => Ok(Vec::new()),
        }
    }

    /// [`Company::end_merged`] without its words: the row as it ended, none where this ended nothing. `beside` is the row whose
    /// requests built it too.
    fn end_by_merges(
        &mut self,
        task_id: &TaskId,
        opened: &LookOpened,
        beside: Option<&Subtask>,
    ) -> Result<Option<Closed>, CompanyError> {
        let store = self.store;
        let questions = self.questions_of(&store.tasks()?.tasks)?;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(
                task_id,
                &*write.plan(&task.id)?,
                &[opened.row.as_str()],
            )?;
            let requests: BTreeSet<ChangeName> = opened
                .requests
                .of(&task)
                .map(|pr| pr.first().into_owned())
                .collect();
            let opens = task.opens_look(row.id(), requests.clone());
            let task = match opens {
                Some(opened) => {
                    self.append(write, task_id.as_str(), opened.into(), None)?
                }
                None => task,
            };
            if row.ended() || row.state.is_none() || task.open_look(row.id()).is_none() {
                return Ok(None);
            }
            let before =
                Waits::of(&write.tasks()?.tasks, |id| write.plan(id), &questions)?;
            let (_, by) = self.looker(&task, &*self.staff()?);
            let results = requests.iter().map(ToString::to_string).collect();
            let end = RowEnd {
                finished: Finished {
                    beside: beside.map(ToString::to_string),
                    ..Company::whole(&row, results, None)
                },
                row,
                by: &by,
                before: &before,
                questions: questions.clone(),
            };
            Ok(Some(self.end_row(write, task_id, end)?))
        })
    }

    /// Ends each row of `built` with the merged requests of the row that `named` gives, whose builder says that they built
    /// it too, and opens its look. Refused, and nothing is ended, where one of them does not wait for that row, is over, or
    /// has a member.
    pub fn look_built(
        &mut self,
        task_id: &TaskId,
        named: &str,
        built: &[Subtask],
    ) -> Result<Vec<BuiltBeside>, CompanyError> {
        let store = self.store;
        let task = store.load(task_id.as_str())?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let row = Company::one_row(task_id, &*store.plan(&task.id)?, &words)?;
        self.its_builder(&task, &row)?;
        let requests = Company::merged_of(&task, &row)?;
        let of = Subtask {
            task: task_id.clone(),
            row: row.id().to_owned(),
        };
        let mut ends = Vec::new();
        for one in built {
            let plan = store.plan(one.task.as_str())?;
            let waits = Company::one_row(&one.task, &plan, &[&one.row])?;
            if let Some(why) = Company::not_beside(&waits, &one.task, &of) {
                return Err(Refusal::new(format!("{one} {why}.")).into());
            }
            ends.push((one, waits));
        }
        let mut over = Vec::new();
        for (one, waits) in ends {
            let opened = LookOpened {
                row: waits.id().to_owned(),
                requests: requests.clone().into(),
            };
            let closed = self.end_by_merges(&one.task, &opened, Some(&of))?;
            if let Some(closed) = closed {
                over.push(BuiltBeside {
                    row: one.clone(),
                    meant: waits.meant_for().into_iter().map(str::to_owned).collect(),
                    closed,
                });
            }
        }
        Ok(over)
    }

    /// Why the builder of the row `of` can't end `row` of `task` as built by the same requests; none where it can.
    pub(crate) fn not_beside(row: &Row, task: &TaskId, of: &Subtask) -> Option<String> {
        match row.taker() {
            _ if row.ended() => Some("is over already".to_owned()),
            _ if !row.rows_before(task).any(|before| before == *of) => {
                Some(format!("does not wait for {of}"))
            }
            Some(member) => Some(format!("is {member}'s: tell them what is built")),
            None => None,
        }
    }

    /// Refuses whoever did not build `row` of `task`: only its builder knows what its requests hold.
    fn its_builder(&self, task: &Task, row: &Row) -> Result<(), CompanyError> {
        let (_, name) = self.looker(task, &*self.staff()?);
        if task.take_of(row).is_some_and(|take| take.name == name) {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "only who built row {} of {} says what its requests hold and what is still to come there.",
            row.id(),
            task.id
        ))
        .into())
    }

    /// The requests of `row` of `task`, all merged; refused while one is open.
    pub(crate) fn merged_of(
        task: &Task,
        row: &Row,
    ) -> Result<BTreeSet<ChangeName>, Refusal> {
        let merged = task.merged_rows(None);
        let merged = merged.get(row.id()).ok_or_else(|| {
            Refusal::new(format!(
                "row {} of {} has an open request or no merged one, so nobody looks at it yet.",
                row.id(),
                task.id
            ))
        })?;
        Ok(merged.iter().map(|(pr, _)| (*pr).clone()).collect())
    }

    /// What the owner of the row that `closed` ended by the merges of `opened` hears of it, and what the leads hear where that member has no row left.
    fn end_words(
        &mut self,
        task_id: &TaskId,
        opened: &LookOpened,
        closed: &Closed,
    ) -> Result<Vec<EndWord>, CompanyError> {
        let roster = self.staff()?;
        let ended = closed.planned.ended(&roster);
        let requests = opened.requests.of(&closed.task);
        let names = requests.map(|one| {
            let change = one.first();
            let shown = closed.task.shown_by(&change);
            shown.map_or_else(|| change.to_string(), ToString::to_string)
        });
        let merged = names.collect::<Vec<_>>().join(", ");
        let mut words: Vec<EndWord> = ended
            .iter()
            .map(|one| EndWord {
                member: one.member.clone(),
                text: format!("{merged} merged. {task_id} {one}"),
            })
            .collect();
        // The end is written: a word to the leads that fails takes the owner's with it no more.
        match self.after_ended(task_id, &ended, None, closed.questions.clone()) {
            Ok(after) => {
                for last in after.last.values() {
                    let leads = closed.task.above(&roster, &self.session.id);
                    words.extend(leads.into_iter().map(|lead| EndWord {
                        member: lead.to_owned(),
                        text: format!("{task_id}: {last}"),
                    }));
                }
            }
            Err(why) => {
                tracing::warn!(task = %task_id, %why, "co-review: the leads do not hear that a member has no row left")
            }
        }
        Ok(words)
    }

    /// The end of `row` with each sentence of its text done, by its merged `results` and what was `seen` of it.
    fn whole(row: &Row, results: Vec<String>, seen: Option<String>) -> Finished {
        let parts = row.sentences().into_iter();
        Finished {
            row: row.id().to_owned(),
            results,
            dropped: None,
            seen,
            parts: parts.map(|says| PartEnd { says, row: None }).collect(),
            met: Vec::new(),
            beside: None,
        }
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
            self.its_builder(&task, &row)?;
            let look = task.open_look(row.id());
            if let Some(holder) = look.and_then(|look| look.holder.as_ref()) {
                return Err(Refusal::new(format!(
                    "{} has the look at row {} of {task_id} already: tell them what comes.",
                    holder.name,
                    row.id()
                ))
                .into());
            }
            let merged = Company::merged_of(&task, &row)?;
            if row.ended() {
                self.write_state(write, task_id, &row, "open")?;
            }
            let later = LookLater {
                row: row.id().to_owned(),
                requests: merged.into(),
                comes: comes.to_owned(),
            };
            let task = self.append(write, task_id.as_str(), later.into(), None)?;
            Ok((task, row))
        })
    }

    /// Opens the look at the done row that `named` gives once more, about its merged requests, whatever the last one there
    /// came to. Refused for an open row, whose last merge opens its look, for one that was given up, and for one without a
    /// merged request.
    pub fn look_again(
        &mut self,
        task_id: &TaskId,
        named: &str,
    ) -> Result<(Task, Row), CompanyError> {
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            let opened = Company::once_more(&task, &row, None)?;
            let task = self.append(write, task_id.as_str(), opened.into(), None)?;
            Ok((task, row))
        })
    }

    /// What opens the look at the done `row` of `task` once more; refused as [`Company::look_again`] tells. A row that the
    /// same write ends by `end` is done too, and its look is also about each request that this end names.
    pub(crate) fn once_more(
        task: &Task,
        row: &Row,
        end: Option<&Finished>,
    ) -> Result<LookOpened, Refusal> {
        let refused =
            |why: &str| Refusal::new(format!("row {} of {} {why}", row.id(), task.id));
        if row.dropped() {
            return Err(refused("was given up, so nobody looks at it."));
        }
        if !row.ended() && end.is_none() {
            return Err(refused("is open: its last merge opens its look."));
        }
        if task.open_look(row.id()).is_some() {
            return Err(refused("has an open look already."));
        }
        let mut requests = task.merged_for(row.id());
        let named = end.into_iter().flat_map(|end| &end.results);
        let named = named.flat_map(|text| PullRequestRef::linked(text));
        requests.extend(named.filter_map(|pr| task.first_name(&pr.subject()).change()));
        task.opens_again(row.id(), requests)
            .ok_or_else(|| refused("has no merged request to look at."))
    }

    /// Notes that the look at the row that `named` gives waits `on` something that can be `seen` later, and frees its holder:
    /// the watcher gives it to a member at rest then. What was `shown` already stays seen, and the look goes on about the
    /// other parts alone. Refused for a moment that passed, or later than [`LONGEST`] from now, and where nothing is left
    /// to see.
    pub fn look_waits(
        &mut self,
        task_id: &TaskId,
        named: &str,
        rest: Rest<'_>,
    ) -> Result<(Task, Row), CompanyError> {
        let Rest { on, seen, shown } = rest;
        let on = Company::worded(on, "say what the look waits for.")?;
        self.clean(on)?;
        match &seen {
            SeenOnce::At(at) if Timestamp::from(*at) <= self.store.now() => {
                return Err(Refusal::new(format!(
                    "{at} has passed: look now, or say when it can be seen."
                ))
                .into());
            }
            SeenOnce::At(at) if Timestamp::from(*at) > self.store.now() + LONGEST => {
                return Err(Refusal::new(format!(
                    "{at} is more than {} days away: name a moment before that, and say then whether it waits on.",
                    LONGEST.as_hours() / 24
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
            let parts = Parts::of(&task, &row, look, shown)?;
            if !shown.is_empty() && parts.unseen() == 0 {
                return Err(Refusal::new(format!(
                    "each part of row {} of {task_id} was seen: `co look works` ends the look.",
                    row.id()
                ))
                .into());
            }
            for part in &parts.told {
                self.clean(&part.saw)?;
            }
            let waits = LookWaits {
                row: row.id().to_owned(),
                on: on.to_owned(),
                seen: Some(seen.clone()),
                shown: parts.told,
            };
            let task = self.append(write, task_id.as_str(), waits.into(), None)?;
            Ok((task, row))
        })
    }

    /// Gives the look at `row` to `member`, a member of the staff that never took the row, in place of `from`, who had it
    /// until now; none where nobody had. Answers who has it from now on. Refused where that is no longer so, and for a row that is held.
    pub fn give_look(
        &mut self,
        task_id: &TaskId,
        row: &str,
        member: &Member,
        from: Option<&Looker>,
    ) -> Result<Looker, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let staff = self.staff()?;
            let (row, look) = self.looked(write, task_id, &task, row)?;
            Company::seen_now(task_id, &task, &staff, &row)?;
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
            let task = self.append(write, task_id.as_str(), given.into(), None)?;
            let look = task.open_look(row.id());
            look.and_then(|look| look.holder.clone()).ok_or_else(|| {
                Refusal::new(format!(
                    "the look at row {} of {task_id} was given, and the task's log has nobody who has it.",
                    row.id()
                ))
                .into()
            })
        })
    }

    /// Gives `member` of `staff` the first of the `free` looks, which nobody had a moment ago, that is for it; whether there
    /// was one. None for a member with a row to work on or a look, whose next conversation begins empty, or who was put to rest.
    pub fn look_at_rest(
        &mut self,
        member: &Member,
        staff: &Roster,
        free: &[Subtask],
    ) -> Result<bool, CompanyError> {
        let stands = self.board(staff)?.now(member);
        if stands.put_to_rest.is_some() || !stands.rests() {
            return Ok(false);
        }
        let fresh = self.awaiting_fresh(staff, Some(&member.session))?;
        if !fresh.is_empty() {
            return Ok(false);
        }
        let for_it = |one: &&Subtask| self.is_for(one, member, staff).unwrap_or(false);
        let Some(Subtask { task, row }) = free.iter().find(for_it) else {
            return Ok(false);
        };
        // Somebody may have got it meanwhile.
        let given = self.give_look(task, row, member, None);
        Ok(given
            .inspect_err(
                |why| tracing::debug!(%task, row, %why, "co-review: a look goes to another member"),
            )
            .is_ok())
    }

    /// Whether the look at `one` is open, had by nobody of `staff`, held by nobody, and at a row that `member` did not build,
    /// as the store's index has it.
    fn is_for(
        &self,
        one: &Subtask,
        member: &Member,
        staff: &Roster,
    ) -> Result<bool, CompanyError> {
        let task = self.store.shared(one.task.as_str())?;
        let plan = self.store.plan(&task.id)?;
        let row = plan.of_id(&one.row).next();
        let (Some(row), Some(look)) = (row, task.open_look(&one.row)) else {
            return Ok(false);
        };
        let holder = look.holder.as_ref();
        let had = holder.is_some_and(|holder| staff.member(&holder.name).is_some());
        let built = task.built_by(row, &member.session, &member.name);
        Ok(!had && !built && Company::seen_now(&one.task, &task, staff, row).is_ok())
    }

    /// Ends the look at the row that `named` gives by what was `found`, in one write with the row: one that works is over
    /// once none of its requests is open, and one that does not is free for its role again, with the finding for whoever
    /// takes it. The end names each part of a row that works of which nothing was said.
    pub fn settle_look(
        &mut self,
        task_id: &TaskId,
        named: &str,
        saw: impl Into<Saw>,
    ) -> Result<Settled, CompanyError> {
        let Saw { found, parts: told } = saw.into();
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
            let (shown, unsaid) = match (&found, &told) {
                (Found::Works(_), Some(told)) => {
                    let parts = Parts::of(&task, &row, look, told)?;
                    for part in &parts.told {
                        self.clean(&part.saw)?;
                    }
                    parts.ends(&said)
                }
                _ => (look.seen.clone(), Vec::new()),
            };
            // One may have merged since the look opened. While another is open, the row is not among the merged ones.
            let results: Vec<String> = match task.merged_rows(None).get(row.id()) {
                Some(merged) => merged.iter().map(|(pr, _)| pr.to_string()).collect(),
                None => look.requests.iter().map(ToString::to_string).collect(),
            };
            let ended = LookEnded {
                row: row.id().to_owned(),
                found: found.clone(),
                shown,
                unsaid,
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
                if row.ended() {
                    self.append(write, task_id.as_str(), ended.into(), None)?;
                    return Ok(Settled::Seen { row: Box::new(row) });
                }
                let before =
                    Waits::of(&write.tasks()?.tasks, |id| write.plan(id), &questions)?;
                self.append(write, task_id.as_str(), ended.into(), None)?;
                let finished = Company::whole(&row, results, Some(said.clone()));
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
            let done = row.ended().then(|| row.clone());
            if done.is_some() && !task.open() {
                self.append(write, task_id.as_str(), ended.into(), None)?;
                return Ok(Settled::Broken { row: Box::new(row) });
            }
            let builder = task.take_of(&row).map(|take| take.name.clone());
            let Some(builder) = builder else {
                // Nobody has it to let go of: it stands open for whom its owner cell names.
                if done.is_some() {
                    self.write_state(write, task_id, &row, "open")?;
                }
                let task = self.append(write, task_id.as_str(), ended.into(), None)?;
                let row =
                    Company::one_row(task_id, &*write.plan(&task.id)?, &[row.id()])?;
                return Ok(Settled::Freed {
                    task: Box::new(task),
                    row: Box::new(row),
                });
            };
            // One that is meant for that member alone stays so; any other is offered to its role.
            let alone = match OwnerCell::try_from(row.owner.as_str()) {
                Ok(OwnerCell::Took { was, .. }) => {
                    matches!(OwnerCell::try_from(was), Ok(OwnerCell::Only(_)))
                }
                _ => false,
            };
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
                handed_on: Stored::default(),
            };
            self.append(write, task_id.as_str(), ended.into(), None)?;
            let (task, row) = self.let_go(write, task_id, left, done.as_ref())?;
            Ok(Settled::Freed {
                task: Box::new(task),
                row: Box::new(row),
            })
        })
    }

    /// `text` without the space around it, refused with `why` where nothing is left.
    pub(crate) fn worded<'t>(text: &'t str, why: &str) -> Result<&'t str, Refusal> {
        Some(text.trim())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| Refusal::new(why))
    }
}
