//! `co memory learned`: what each member of a task says it learned on it, a note it wrote or nothing, before its close
//! or after it, and who has not said it yet.

use co_core::{
    Learned,
    NoteId,
    Refusal,
};
use co_ledger::notes::Notes;
use co_store::{
    raised::TaskQuestions,
    roster::{
        Directory,
        Roster,
    },
    store::ReadStore,
    task::{
        Task,
        Tasks,
    },
};

use crate::company::{
    Company,
    CompanyError,
};

impl Company<'_> {
    /// Records what this session's member `learned` on a task, open or closed. An answer holds for the task for good: a
    /// note named before is not recorded again, nor `nothing` after any answer.
    pub fn learned(
        &mut self,
        task_id: &str,
        learned: Learned,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            self.member(&task, &[])?;
            if let Some(note) = learned.note {
                self.wrote(&Notes::of(write)?, note)?;
            }
            let said = task
                .member_of(&self.session)
                .and_then(|member| task.learned.get(member));
            let new = match (said, learned.note) {
                (None, _) => true,
                (Some(notes), Some(note)) => !notes.contains(&note),
                (Some(_), None) => false,
            };
            match new {
                true => self.append(write, task_id, learned.into(), None),
                false => Ok(task),
            }
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Refuses a note that is not in `notes` or that another member wrote.
    pub(crate) fn wrote(&self, notes: &Notes, id: NoteId) -> Result<(), CompanyError> {
        let directory = Directory::load(self.store.as_ref())?;
        let member = directory.member(&self.session).unwrap_or(&self.session.id);
        let by = &notes.note(id)?.note.by;
        if by != directory.label(member) {
            let nothing = Learned::NOTHING;
            return Err(Refusal::new(format!(
                "{id} is {by}'s note: name one you wrote, or `{nothing}`."
            ))
            .into());
        }
        Ok(())
    }

    /// The sessions of `task`'s members who have not said what they learned; `roster` names who owes no answer, by
    /// what `questions` were asked in the task.
    pub(crate) fn unanswered(
        &self,
        task: &Task,
        roster: &Roster,
        questions: &TaskQuestions,
    ) -> Result<Vec<String>, CompanyError> {
        let exempt = roster.owe_none(task, questions, self.build)?;
        let members = task.members.keys().filter(|member| {
            let member = member.as_str();
            !exempt.contains(member) && !task.learned.contains_key(member)
        });
        Ok(members.cloned().collect())
    }
}
