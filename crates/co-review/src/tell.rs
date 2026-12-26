//! `co tell`: what a member that works on a task tells the owner, in the task's talk on the page.

use co_core::{
    Refusal,
    Told,
    attached::Attached,
};
use co_store::task::{
    Task,
    Tasks as _,
};
use jiff::{
    Timestamp,
    tz::TimeZone,
};

use crate::company::{
    Company,
    CompanyError,
};

impl Company<'_> {
    /// Writes `text` into the log of an open task, with what `files` stores for it: nothing is stored for a note that is
    /// refused. Whether this session's member told the owner something there on the same day already, in UTC.
    pub fn tell_owner(
        &mut self,
        task_id: &str,
        text: String,
        files: impl FnOnce() -> Result<Vec<Attached>, Refusal>,
    ) -> Result<bool, CompanyError> {
        let store = self.store;
        let bare = Told {
            text,
            files: Vec::new(),
        };
        self.takes_note(&store.as_ref().load(task_id)?, &bare)?;
        let told = Told {
            files: files()?,
            ..bare
        };
        store.write(|write| {
            let task = write.load(task_id)?;
            self.takes_note(&task, &told)?;
            let day = |moment: Timestamp| moment.to_zoned(TimeZone::UTC).date();
            let today = day(write.now());
            let member = task.member_of(&self.session);
            let again = task
                .notes()
                .any(|note| Some(note.by) == member && day(note.at.into()) == today);
            self.append(write, task_id, told.clone().into(), None)?;
            Ok(again)
        })
    }

    /// Refuses what is no note of a member that works on the open `task`.
    fn takes_note(&self, task: &Task, told: &Told) -> Result<(), CompanyError> {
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
