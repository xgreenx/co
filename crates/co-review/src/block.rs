//! `co block` and `co resolve`: a question a member cannot settle alone, sent up its role's chain or to a topic's
//! owner, and the answer that closes it.

use co_core::{Blocker, MANAGER, Refusal, Resolved};
use co_store::task::{Task, Tasks};

use crate::company::{Company, CompanyError};

/// What blocks a task, as the member it blocks asks it.
#[derive(Clone, Copy, Debug)]
pub struct Block<'a> {
    /// What blocks.
    pub what: &'a str,
    /// The ways on it names.
    pub options: &'a [String],
    /// The one it recommends.
    pub recommend: &'a str,
    /// The topic whose owner answers it; none asks whom the member's role escalates to.
    pub topic: Option<&'a str>,
}

impl Company<'_> {
    /// Records `block` as a blocker of `task_id` from this session's role, numbered after the task's blockers.
    pub fn block(&mut self, task_id: &str, block: &Block<'_>) -> Result<Task, CompanyError> {
        let Block {
            what,
            options,
            recommend,
            topic,
        } = *block;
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
