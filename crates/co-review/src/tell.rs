//! `co tell`: what a member that works on a task tells the owner, in the task's talk on the page.

use co_core::{
    Refusal,
    Told,
    attached::Attached,
};
use co_store::{
    Plan,
    stamp::UtcDay as _,
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::company::{
    Company,
    CompanyError,
};

impl Company<'_> {
    /// Writes `bare`, a note without its files, into the log of an open task, with what `files` stores for it: nothing is
    /// stored for a note that is refused. Whether this session's member told the owner something there on the same day
    /// already, in UTC, at the same row or at none, answers about time aside.
    pub fn tell_owner(
        &mut self,
        task_id: &str,
        bare: Told,
        files: impl FnOnce() -> Result<Vec<Attached>, Refusal>,
    ) -> Result<bool, CompanyError> {
        let store = self.store;
        let read = store.as_ref();
        self.takes_note(&read.load(task_id)?, &*read.plan(task_id)?, &bare)?;
        let told = Told {
            files: files()?,
            ..bare
        };
        store.write(|write| {
            let task = write.load(task_id)?;
            self.takes_note(&task, &*write.plan(task_id)?, &told)?;
            let today = write.now().utc_day();
            let member = task.member_of(&self.session);
            // An answer about a row's time is no note of the day's work.
            let again = told.late.is_none()
                && task.notes().any(|note| {
                    Some(note.by) == member
                        && note.told.late.is_none()
                        && note.told.row == told.row
                        && Timestamp::from(note.at).utc_day() == today
                });
            self.append(write, task_id, told.clone().into(), None)?;
            Ok(again)
        })
    }

    /// Refuses what is no note of a member that works on the open `task`, which has `plan`.
    fn takes_note(
        &self,
        task: &Task,
        plan: &Plan,
        told: &Told,
    ) -> Result<(), CompanyError> {
        self.member(task, &[])?;
        if !task.open() {
            return Err(Refusal::new(format!(
                "{} is closed: its talk takes no note.",
                task.id
            ))
            .into());
        }
        if told.text.trim().is_empty() {
            return Err(
                Refusal::new("the note is empty: say what the owner is to know.").into(),
            );
        }
        if let Some(row) = &told.row
            && plan.rows().iter().all(|planned| planned.id() != row)
        {
            let why = format!("the plan of {} has no row `{row}`.", task.id);
            return Err(Refusal::new(why).into());
        }
        if let Some(late) = &told.late {
            if !task.row_takes.contains_key(&late.row) {
                let why = format!(
                    "{} has no row `{}` that somebody took: its time ran out for nobody.",
                    task.id, late.row
                );
                return Err(Refusal::new(why).into());
            }
            let member = task.member_id(&self.session.id);
            if !task.held(&late.row, member) {
                let why = format!(
                    "{member} never took `{}` of {}: only a member who took it answers for its time.",
                    late.row, task.id
                );
                return Err(Refusal::new(why).into());
            }
        }
        let names = told.files.iter().map(|file| file.name.to_string());
        let mut texts = names.chain([told.text.clone()]);
        if texts.any(|text| self.config.approvals.split_secret(&text).is_some()) {
            let why =
                "the note holds what looks like a credential, so it was written nowhere.";
            return Err(Refusal::new(why).into());
        }
        Ok(())
    }
}
