//! `co resolve`: the answer that closes a blocker of a task's own log.

use co_core::{
    MANAGER,
    QuestionId,
    Refusal,
    Resolved,
    TaskId,
};
use co_store::{
    called::called,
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
    /// Records `decision` as the answer to `task_id`'s open blocker `id`; the role it is addressed to answers it, or
    /// the manager.
    pub fn resolve(
        &mut self,
        task_id: &TaskId,
        id: &str,
        decision: &str,
    ) -> Result<Task, CompanyError> {
        if let Ok(question) = id.parse::<QuestionId>() {
            return Err(Refusal::new(format!(
                "{question} is a question: `co answer {question} \"<answer>\"` ends it."
            ))
            .into());
        }
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id.as_str())?;
            let role = self.member(&task, &[])?.to_owned();
            self.clean(decision)?;
            let open = task
                .blockers
                .get(id)
                .filter(|_| !task.resolutions.contains_key(id));
            let Some(blocker) = open else {
                return Err(
                    Refusal::new(format!("no open blocker {id} in {task_id}.")).into()
                );
            };
            let to = &blocker.body.to;
            if role != *to && role != MANAGER {
                return Err(Refusal::new(format!(
                    "{id} is addressed to {}; this session is {}.",
                    called(to),
                    called(&role)
                ))
                .into());
            }
            let resolved = Resolved {
                blocker: id.to_owned(),
                decision: decision.to_owned(),
            };
            self.append(write, task_id.as_str(), resolved.into(), None)
        })
    }
}
