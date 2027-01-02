//! What a member says it learned on a task or in one of its rows, before its close or after it: a note it wrote, a
//! sentence that is no note yet, or nothing; and who has not said it yet. A row's end may offer drafts of its summary,
//! and [`Company::draft_of`] gives back the one a member names.

use co_core::{
    Body,
    Learned,
    NoteId,
    Refusal,
};
use co_ledger::notes::Notes;
use co_store::{
    order::Subtask,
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
                true => self.append(write, task_id, learned.clone().into(), None),
                false => Ok(task),
            }
        })
    }

    /// The draft with this number, from 1, that the end of the row `of` gave this session's member.
    pub fn draft_of(&self, of: &Subtask, n: usize) -> Result<String, CompanyError> {
        let task = self.store.load(of.task.as_str())?;
        let own = task.member_of(&self.session).unwrap_or(&self.session.id);
        let mut asked = task.events.iter().filter_map(|event| match &event.body {
            Body::Finished(end) if end.row == of.row => {
                end.asked.iter().find(|asked| asked.member == own)
            }
            _ => None,
        });
        let drafts = asked.next_back().map_or(&[][..], |asked| &asked.drafts);
        let draft = n.checked_sub(1).and_then(|at| drafts.get(at));
        draft.cloned().ok_or_else(|| {
            Refusal::new(format!(
                "{of} gave you {} drafts, and none is {n}.",
                drafts.len()
            ))
            .into()
        })
    }

    /// Records what this session's member `learned` in the row `of`: a sentence, a note it wrote or nothing. It counts for the whole
    /// task too, so the close asks it no more. The same answer is recorded once, and `nothing` after another one not at all.
    pub fn learned_in(
        &mut self,
        of: &Subtask,
        learned: Learned,
    ) -> Result<Learned, CompanyError> {
        if let Some(says) = &learned.says {
            self.clean(says)?;
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(of.task.as_str())?;
            self.member(&task, &[])?;
            let row = Company::one_row(&of.task, &*write.plan(&task.id)?, &[&of.row])?;
            if let Some(note) = learned.note {
                self.wrote(&Notes::of(write)?, note)?;
            }
            let learned = Learned {
                row: Some(row.id().to_owned()),
                ..learned.clone()
            };
            let own = task.member_of(&self.session).unwrap_or(&self.session.id);
            let said: Vec<&Learned> = task
                .events
                .iter()
                .filter(|event| task.member_id(&event.session) == own)
                .filter_map(|event| match &event.body {
                    Body::Learned(said) if said.row == learned.row => Some(&**said),
                    _ => None,
                })
                .collect();
            let is_nothing = learned.note.is_none() && learned.says.is_none();
            let again = said.contains(&&learned) || (is_nothing && !said.is_empty());
            if !again {
                self.append(write, &task.id, learned.clone().into(), None)?;
            }
            Ok(learned)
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
