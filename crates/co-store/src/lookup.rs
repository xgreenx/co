//! The questions across tasks that the daemon answers from its index: which task links a pull request, who holds a
//! role, which tasks cite an id, and which open tasks a member is on.

use co_core::daemon::Route;
use co_core::{MemberName, PullRequestRef, TaskId};
use serde::{Deserialize, Serialize};

/// A question across tasks, which the daemon answers from its index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lookup {
    /// The task that links this pull request: the open one, else a closed one.
    TaskOf(PullRequestRef),
    /// The members who hold this role in an open task.
    Holders(String),
    /// The tasks whose log cites this id (`P-`, `D-`, `M-` or `T-`); the index keeps each line's cited ids.
    Citing(String),
    /// The open tasks this member is on, by its name on the staff.
    Memberships(MemberName),
}

/// One open task a member is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    /// The task.
    pub task: TaskId,
    /// The member's role in it.
    pub role: String,
}

/// The answer to a [`Lookup`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    /// The linking task, or none. Two open tasks linking one pull request refuse instead.
    Task(Option<TaskId>),
    /// The holders of the role.
    Members(Vec<MemberName>),
    /// The citing tasks.
    Tasks(Vec<TaskId>),
    /// The member's open tasks.
    Memberships(Vec<Membership>),
}

/// `store.lookup`: one cross-task question.
pub struct LookupRoute;

impl Route for LookupRoute {
    const NAME: &'static str = "store.lookup";
    type Ask = Lookup;
    type Answer = Found;
}
