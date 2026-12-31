//! `staff.chats`: the action that the chat of each member holds, and what that waits for.

use std::collections::BTreeMap;

use co_core::{
    ChangeName,
    NamesChange as _,
    TaskId,
    daemon::Route,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Act,
    Action,
};
use crate::task::{
    Listing,
    Task,
};

/// `staff.chats`: what the chat of each member holds, by the member's session. Each chat's title reads it, so it names no
/// caller.
pub struct ChatsRoute;

impl Route for ChatsRoute {
    const NAME: &'static str = "staff.chats";
    type Ask = ();
    type Answer = BTreeMap<String, InChat>;
    const WRITES: bool = false;
}

/// What a chat holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InChat {
    /// Of the actions that its conversation was given and that are not over the last one; while that waits, the last row that
    /// the member can go on with, if there is any.
    pub action: Action,
    /// The task that it is part of; none where no task holds it.
    pub task: Option<TaskId>,
    /// What that waits for before its member goes on, such as `its review`; none where the move is the member's.
    pub waits: Option<String>,
}

impl Act {
    /// The one of `tasks` that it is part of; none where none of them holds it.
    pub fn task_in<'t>(&self, tasks: &'t Listing) -> Option<&'t Task> {
        let id = match self {
            Act::Work(row)
            | Act::Look(row)
            | Act::Draft { row, .. }
            | Act::Research(row) => &row.task,
            Act::Agree(task) => task,
            Act::Review { change, .. } | Act::Cover(change) => {
                return tasks.task_of(&change.subject());
            }
            Act::Other { .. } => return None,
        };
        tasks.iter().find(|task| task.id == id.as_str())
    }

    /// It in the few words that a chat's title has room for: `Menu`, `review of shop#7`.
    pub fn short(&self) -> String {
        let change = |change: &ChangeName| match change {
            ChangeName::Number(number) => number.to_string(),
            ChangeName::PullRequest(pr) => {
                let name = pr.repo.as_str();
                let name = name.split_once('/').map_or(name, |(_, name)| name);
                format!("{name}#{}", pr.number)
            }
        };
        match self {
            Act::Work(row) => row.row.clone(),
            Act::Review { change: on, .. } => format!("review of {}", change(on)),
            Act::Cover(on) => format!("the owner's word on {}", change(on)),
            Act::Draft { row, .. } => format!("draft of {}", row.row),
            Act::Agree(task) => format!("plan of {task}"),
            Act::Look(row) => format!("look at {}", row.row),
            Act::Research(on) => format!("questions on {}", on.row),
            Act::Other { kind, on } => format!("{kind} {on}"),
        }
    }
}
