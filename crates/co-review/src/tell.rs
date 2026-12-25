//! `co tell`: what a member that works on a task tells the owner, in the task's talk on the page.

use co_core::{Refusal, Told};
use co_store::store::Writer as _;
use co_store::task::Tasks as _;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::company::{Company, CompanyError};

impl Company<'_> {
    /// Writes `told` into the log of an open task. Whether this session's member told the owner something there on the
    /// same day already, in UTC.
    pub fn tell(&mut self, task_id: &str, told: Told) -> Result<bool, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[])?;
            if !task.open() {
                return Err(Refusal::new(format!("{task_id} is closed: its talk takes no note.")).into());
            }
            if told.text.trim().is_empty() {
                return Err(Refusal::new("the note is empty: say what the owner is to know.").into());
            }
            let names = told.files.iter().map(|file| file.name.to_string());
            let mut texts = names.chain([told.text.clone()]);
            if texts.any(|text| self.config.approvals.split_secret(&text).is_some()) {
                let why = "the note holds what looks like a credential, so it was written nowhere.";
                return Err(Refusal::new(why).into());
            }
            let day = |moment: Timestamp| moment.to_zoned(TimeZone::UTC).date();
            let today = day(write.now());
            let member = task.member_of(&self.session);
            let again = task
                .notes()
                .any(|note| Some(note.by) == member && day(note.at.into()) == today);
            self.append(write, task_id, told.into(), None)?;
            Ok(again)
        })
    }
}
