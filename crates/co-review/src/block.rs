//! `co block` and `co resolve`: a question a member cannot settle alone, sent up its role's chain or to a topic's
//! owner, and the answer that closes it.

use co_core::company::OWNER_WORD;
use co_core::details::{Belongs, Details, Draft, Say};
use co_core::{Blocker, MANAGER, OneLine as _, Refusal, Resolved, TaskId, TooLong};
use co_store::roster::Directory;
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
    /// What the owner needs to decide on it, its answers in place of `options`; none given to a role.
    pub details: Option<&'a Draft>,
}

impl Company<'_> {
    /// Records `block` as a blocker of `task_id` from this session's role, numbered after the task's blockers.
    pub fn block(&mut self, task_id: &str, block: &Block<'_>) -> Result<Task, CompanyError> {
        let Block {
            what,
            options,
            recommend,
            topic,
            details,
        } = *block;
        let store = self.store;
        store.write(|write| {
            let task = write.load(task_id)?;
            let role = self.member(&task, &[])?.to_owned();
            let text: Vec<&str> = [what]
                .into_iter()
                .chain(options.iter().map(String::as_str))
                .chain([recommend])
                .chain(details.into_iter().flat_map(Draft::texts))
                .collect();
            self.clean(&text.join("\n"))?;
            let to = self.config.routing.escalate(&role, topic)?;
            let details = match (to.as_str(), details) {
                (OWNER_WORD, given) => {
                    given
                        .map_or(Ok(()), |given| given.decides_nothing(None))
                        .map_err(Refusal::from)?;
                    TooLong::check(what).map_err(|e| Refusal::new(e.to_string()))?;
                    if !what.is_one_line() {
                        return Err(Refusal::new(
                            "a blocker to the owner is one line: say in one sentence what blocks, and the rest in `--why`",
                        )
                        .into());
                    }
                    Some(self.decidable(task_id, given, recommend)?)
                }
                (_, None) => None,
                (_, Some(_)) => {
                    return Err(Refusal::new(format!(
                        "this blocker goes to {to}, and only one to the owner takes the owner's details"
                    ))
                    .into());
                }
            };
            let options = match &details {
                Some(details) => details.choices.iter().map(|choice| choice.say.to_string()).collect(),
                None => options.to_vec(),
            };
            let blocker = Blocker {
                id: format!("B{}", task.blockers.len() + 1),
                role,
                what: what.to_owned(),
                to,
                options,
                recommend: recommend.to_owned(),
                details,
            };
            self.append(write, task_id, blocker.into(), None)
        })
    }

    /// The details of a blocker of `task_id` to the owner; refused unless `given` has them whole, and for a member that
    /// is none.
    fn decidable(&self, task_id: &str, given: Option<&Draft>, recommend: &str) -> Result<Details, CompanyError> {
        let task = task_id.parse::<TaskId>().map_err(|e| Refusal::new(e.to_string()))?;
        let draft = Draft {
            task: Some(Belongs::Task(task)),
            ..given.cloned().unwrap_or_default()
        };
        let directory = Directory::load(self.store)?;
        draft
            .held_members()
            .try_for_each(|name| directory.resolve(name.as_str()).map(drop))?;
        let recommend = recommend.parse::<Say>().map_err(|e| Refusal::new(e.to_string()))?;
        Ok(draft.over(None, &recommend).map_err(Refusal::from)?)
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
