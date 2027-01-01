//! limits.toml: what a member never takes, beside its role.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    ids::{
        MemberName,
        TaskId,
    },
    subject::{
        PullRequestRef,
        Repo,
    },
};

/// What the members never take, as limits.toml lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "LimitsFile")]
pub struct StaffLimits {
    /// The limits, in the file's order.
    pub limits: Vec<Limit>,
    /// Whether nobody takes a large row before its design: `routing.toml` says so, by naming where designs lie.
    pub designs_first: bool,
    /// The tasks whose texts stay with their members: no other reads a design of theirs, so none is opened.
    pub closed: Vec<TaskId>,
}

impl StaffLimits {
    /// Whether a large row of `task` waits for its design.
    pub fn designs_first_in(&self, task: &str) -> bool {
        self.designs_first && !self.closed.iter().any(|closed| closed.as_str() == task)
    }
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsFile {
    #[serde(default, rename = "limit")]
    limits: Vec<Limit>,
}

impl From<LimitsFile> for StaffLimits {
    fn from(file: LimitsFile) -> StaffLimits {
        StaffLimits {
            limits: file.limits,
            designs_first: false,
            closed: Vec::new(),
        }
    }
}

/// One thing one member never takes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    /// The member's name.
    pub member: MemberName,
    /// What it never takes.
    pub never: Never,
    /// Why.
    pub reason: String,
}

/// What a limit keeps its member from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Never {
    /// The review of a pull request.
    Reviews,
    /// Any work on these repositories.
    Repos(Vec<Repo>),
    /// Any work or message: the member is off.
    Anything,
}

/// Work about to reach a member its role alone would give it to.
#[derive(Clone, Copy, Debug)]
pub enum Work<'a> {
    /// A message to the role. One that links a pull request counts as a review of it.
    Message(&'a str),
    /// A review seat on a change of this repository.
    Seat(&'a Repo),
    /// A plan row that works in these repositories, as its task names them.
    Row(&'a [Repo]),
}

/// A member its limit kept from a piece of work, and the limit in words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassedOver {
    /// The member.
    pub name: MemberName,
    /// What it never takes and why, as [`Limit`] prints it, or that it wrote the change.
    pub limit: String,
}

impl StaffLimits {
    /// The limits of the member `name`.
    pub fn of(&self, name: &str) -> impl Iterator<Item = &Limit> {
        self.limits
            .iter()
            .filter(move |limit| limit.member.as_str() == name)
    }

    /// The limit that keeps the member `name` off, taking nothing; none while it works.
    pub fn off(&self, name: &str) -> Option<&Limit> {
        self.of(name).find(|limit| limit.never == Never::Anything)
    }

    /// The member `name` passed over for `work`, by the first of its limits that keeps it from that; none where it
    /// takes the work.
    pub fn over(&self, name: &str, work: Work<'_>) -> Option<PassedOver> {
        self.of(name)
            .find(|limit| limit.never.covers(work))
            .map(|limit| PassedOver {
                name: limit.member.clone(),
                limit: limit.to_string(),
            })
    }
}

impl Never {
    fn covers(&self, work: Work<'_>) -> bool {
        match (self, work) {
            (Never::Anything, _) | (Never::Reviews, Work::Seat(_)) => true,
            (Never::Reviews, Work::Message(text)) => {
                PullRequestRef::linked(text).next().is_some()
            }
            (Never::Reviews, Work::Row(_)) => false,
            (Never::Repos(repos), Work::Message(text)) => {
                repos.iter().any(|repo| repo.named_in(text))
            }
            (Never::Repos(repos), Work::Seat(repo)) => repos.contains(repo),
            (Never::Repos(repos), Work::Row(works)) => {
                repos.iter().any(|repo| works.contains(repo))
            }
        }
    }
}

impl fmt::Display for Never {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Never::Anything => f.write_str("takes nothing"),
            Never::Reviews => f.write_str("takes no reviews"),
            Never::Repos(repos) => {
                let names: Vec<&str> = repos.iter().map(Repo::as_str).collect();
                write!(f, "takes nothing on {}", names.join(" or "))
            }
        }
    }
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.never, self.reason)
    }
}

impl fmt::Display for PassedOver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.name, self.limit)
    }
}
