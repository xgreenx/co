//! `co block` and `co resolve`: a question a member cannot settle alone, sent up its role's chain or to a topic's
//! owner, and the answer that closes it.

use co_core::{Blocker, MANAGER, Refusal, Resolved};
use co_store::task::{Task, Tasks};

use crate::company::{Company, CompanyError};

impl Company<'_> {
    /// Records a blocker of `task_id` from this session's role: `what` blocks, with the `options` it names and the one
    /// it `recommend`s. It goes to whom the role escalates to, or to `topic`'s owner, and is numbered after the task's
    /// blockers.
    pub fn block(
        &mut self,
        task_id: &str,
        what: &str,
        options: &[String],
        recommend: &str,
        topic: Option<&str>,
    ) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            let role = self.member(&task, &[])?.to_owned();
            let text: Vec<&str> = [what]
                .into_iter()
                .chain(options.iter().map(String::as_str))
                .chain([recommend])
                .collect();
            self.clean(&text.join("\n"))?;
            let to = self.config.routing.escalate(&role, topic)?;
            let blocker = Blocker {
                id: format!("B{}", task.blockers.len() + 1),
                role,
                what: what.to_owned(),
                to,
                options: options.to_vec(),
                recommend: recommend.to_owned(),
            };
            self.append(write, task_id, blocker.into(), None)
        })
    }

    /// Records `decision` as the answer to `task_id`'s open blocker `id`; the role it is addressed to answers it, or
    /// the manager.
    pub fn resolve(&mut self, task_id: &str, id: &str, decision: &str) -> Result<Task, CompanyError> {
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            let role = self.member(&task, &[])?.to_owned();
            self.clean(decision)?;
            let open = task.blockers.get(id).filter(|_| !task.resolutions.contains_key(id));
            let Some(blocker) = open else {
                return Err(Refusal::new(format!("no open blocker {id} in {task_id}.")).into());
            };
            let to = &blocker.body.to;
            if role != *to && role != MANAGER {
                return Err(Refusal::new(format!("{id} is addressed to {to}; this session is {role}.")).into());
            }
            let resolved = Resolved {
                blocker: id.to_owned(),
                decision: decision.to_owned(),
            };
            self.append(write, task_id, resolved.into(), None)
        })
    }
}
