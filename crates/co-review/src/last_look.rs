//! The end of a plan row by its last merge, what its builder says of that end, and the word of a member that a row which
//! ended does not work.

use std::collections::BTreeSet;

use co_core::{
    ChangeName,
    Finished,
    Found,
    Left,
    LookEnded,
    LookLater,
    LookOpened,
    LookTaken,
    PartEnd,
    Refusal,
    Stored,
    TaskId,
};
use co_store::{
    OwnerCell,
    Row,
    Waits,
    order::Subtask,
    roster::Roster,
    task::{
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

/// What becomes of a row that ended and does not work.
#[derive(Debug)]
pub enum Failed {
    /// It is free again, before all others.
    Freed(Box<Row>),
    /// Its task is closed, so nobody can take it there.
    Broken(Box<Row>),
}

impl Company<'_> {
    /// This session's member and its name, as `task` and `staff` know it.
    fn looker(&self, task: &Task, staff: &Roster) -> (String, String) {
        let own = self.member_of(task, staff).unwrap_or(&self.session.id);
        (own.to_owned(), task.name_of(own, staff).to_owned())
    }

    /// Ends the row `named` of `task_id`, whose `requests` are all merged. Answers what the members hear of the end, none where
    /// it was over already, those merges end it no more, or its table has no `state` column.
    pub fn end_merged(
        &mut self,
        task_id: &TaskId,
        named: &str,
        requests: &BTreeSet<ChangeName>,
    ) -> Result<Vec<EndWord>, CompanyError> {
        match self.end_by_merges(task_id, named, requests, None)? {
            Some(closed) => self.end_words(task_id, requests, &closed),
            None => Ok(Vec::new()),
        }
    }

    /// [`Company::end_merged`] without its words: the row as it ended, none where this ended nothing. `beside` is the row whose
    /// requests built it too.
    fn end_by_merges(
        &mut self,
        task_id: &TaskId,
        named: &str,
        requests: &BTreeSet<ChangeName>,
        beside: Option<&Subtask>,
    ) -> Result<Option<Closed>, CompanyError> {
        let store = self.store;
        let questions = self.questions_of(&store.tasks()?.tasks)?;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &[named])?;
            let ends = task.ends_by(row.id(), requests);
            if row.ended() || row.state.is_none() || !ends {
                return Ok(None);
            }
            let before =
                Waits::of(&write.tasks()?.tasks, |id| write.plan(id), &questions)?;
            let (_, by) = self.looker(&task, &*self.staff()?);
            let results = requests.iter().map(ToString::to_string).collect();
            let end = RowEnd {
                finished: Finished {
                    beside: beside.map(ToString::to_string),
                    ..Company::whole(&row, results)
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
    /// it too. Refused, and nothing is ended, where one of them does not wait for that row, is over, or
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
            let closed =
                self.end_by_merges(&one.task, waits.id(), &requests, Some(&of))?;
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

    /// Refuses whoever did not build `row` of `task`: only its builder knows what its requests hold and how far it is.
    pub(crate) fn its_builder(&self, task: &Task, row: &Row) -> Result<(), CompanyError> {
        let (_, name) = self.looker(task, &*self.staff()?);
        if task.take_of(row).is_some_and(|take| take.name == name) {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "only who built row {} of {} says what its requests hold, how far it is and what is still to come there.",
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
                "row {} of {} has an open request or no merged one.",
                row.id(),
                task.id
            ))
        })?;
        Ok(merged.iter().map(|(pr, _)| (*pr).clone()).collect())
    }

    /// What the owner of the row that `closed` ended by the merges of `requests` hears of it, and what the leads hear where that member has no row left.
    fn end_words(
        &mut self,
        task_id: &TaskId,
        requests: &BTreeSet<ChangeName>,
        closed: &Closed,
    ) -> Result<Vec<EndWord>, CompanyError> {
        let roster = self.staff()?;
        let ended = closed.planned.ended(&roster);
        let names = requests.iter().map(|one| {
            let shown = closed.task.shown_by(one);
            shown.map_or_else(|| one.to_string(), ToString::to_string)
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

    /// The end of `row` with each sentence of its text done, by its merged `results`.
    fn whole(row: &Row, results: Vec<String>) -> Finished {
        let parts = row.sentences().into_iter();
        Finished {
            row: row.id().to_owned(),
            results,
            dropped: None,
            seen: None,
            parts: parts.map(|says| PartEnd { says, row: None }).collect(),
            met: Vec::new(),
            beside: None,
        }
    }

    /// Notes that more `comes` in the row that `named` gives, as its builder says: what is merged of it does
    /// not end it.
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

    /// What the word that the done `row` of `task` does not work is about: its merged requests. Refused for an open row, for
    /// one that was given up, and for one without a merged request.
    pub(crate) fn failed_with(task: &Task, row: &Row) -> Result<LookOpened, Refusal> {
        let refused =
            |why: &str| Refusal::new(format!("row {} of {} {why}", row.id(), task.id));
        if row.dropped() {
            return Err(refused("was given up, so there is nothing of it to mend."));
        }
        if !row.ended() {
            return Err(refused("is not done yet: tell its builder what fails."));
        }
        let mut requests = task.ended_with(row.id());
        requests.extend(task.merged_for(row.id()));
        if requests.is_empty() {
            return Err(refused("has no merged request that could fail."));
        }
        Ok(LookOpened {
            row: row.id().to_owned(),
            requests: requests.into(),
        })
    }

    /// Notes that the done row that `named` gives does not work, by what this session's member `saw`, and frees it for its
    /// role again in the same write, before all others and with the finding for whoever takes it.
    pub fn look_fails(
        &mut self,
        task_id: &TaskId,
        named: &str,
        saw: &str,
    ) -> Result<Failed, CompanyError> {
        let saw = Company::worded(saw, "say what does not work.")?.to_owned();
        self.clean(&saw)?;
        let words: Vec<&str> = named.split_whitespace().collect();
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let row = Company::one_row(task_id, &*write.plan(&task.id)?, &words)?;
            let about = Company::failed_with(&task, &row)?;
            let names = about.requests.of(&task);
            let results: Vec<String> =
                names.map(|name| name.first().to_string()).collect();
            let builder = task.take_of(&row).map(|take| take.name.clone());
            let (_, name) = self.looker(&task, &*self.staff()?);
            let id = row.id().to_owned();
            let taken = LookTaken {
                row: id.clone(),
                name,
            };
            let ended = LookEnded {
                row: id.clone(),
                found: Found::Fails(saw.clone()),
                shown: Vec::new(),
                unsaid: Vec::new(),
            };
            // An older version reads who saw it from the same three lines.
            self.append(write, task_id.as_str(), about.into(), None)?;
            self.append(write, task_id.as_str(), taken.into(), None)?;
            self.append(write, task_id.as_str(), ended.into(), None)?;
            if !task.open() {
                return Ok(Failed::Broken(Box::new(row)));
            }
            let Some(builder) = builder else {
                // Nobody has it to let go of: it stands open for whom its owner cell names.
                self.write_state(write, task_id, &row, "open")?;
                let row = Company::one_row(task_id, &*write.plan(&task.id)?, &[&id])?;
                return Ok(Failed::Freed(Box::new(row)));
            };
            // One that is meant for that member alone stays so; any other is offered to its role.
            let alone = match OwnerCell::try_from(row.owner.as_str()) {
                Ok(OwnerCell::Took { was, .. }) => {
                    matches!(OwnerCell::try_from(was), Ok(OwnerCell::Only(_)))
                }
                _ => false,
            };
            let done = row.clone();
            let left = Left {
                name: builder,
                row: row.label,
                waits: Vec::new(),
                branch: None,
                done: results.join(", "),
                left: saw.clone(),
                tried: String::new(),
                known: String::new(),
                changes: String::new(),
                because: None,
                back: (!alone).then(|| saw.clone()),
                handed_on: Stored::default(),
            };
            let (_, row) = self.let_go(write, task_id, left, Some(&done))?;
            Ok(Failed::Freed(Box::new(row)))
        })
    }

    /// `text` without the space around it, refused with `why` where nothing is left.
    pub(crate) fn worded<'t>(text: &'t str, why: &str) -> Result<&'t str, Refusal> {
        Some(text.trim())
            .filter(|text| !text.is_empty())
            .ok_or_else(|| Refusal::new(why))
    }
}
