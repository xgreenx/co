//! limits.toml: what a member never takes, beside its role, and which asks are their reader's alone.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    ids::MemberName,
    subject::{
        PullRequestRef,
        Repo,
    },
};

/// What the members never take, as limits.toml lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffLimits {
    /// The words of an ask that nobody but its reader is offered; none where the file leaves them to the program.
    pub alone: Option<Vec<String>>,
    /// The limits, in the file's order.
    #[serde(default, rename = "limit")]
    pub limits: Vec<Limit>,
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
    /// The review of a pull request, a plan row that is one included.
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
    /// A review seat on a pull request.
    Seat(&'a PullRequestRef),
    /// A plan row.
    Row {
        /// The repositories it works in, as its task names them.
        repos: &'a [String],
        /// Whether its whole work is a review.
        review: bool,
    },
}

/// A member kept from a piece of work, and by what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassedOver {
    /// The member.
    pub name: MemberName,
    /// What it never takes and why, as [`Limit`] prints it, or what else speaks against it.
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
            (Never::Reviews, Work::Row { review, .. }) => review,
            (Never::Repos(repos), Work::Message(text)) => {
                repos.iter().any(|repo| repo.named_in(text))
            }
            (Never::Repos(repos), Work::Seat(pr)) => repos.contains(&pr.repo),
            (Never::Repos(repos), Work::Row { repos: works, .. }) => {
                repos.iter().any(|repo| {
                    works
                        .iter()
                        .any(|work| work.eq_ignore_ascii_case(repo.as_str()))
                })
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
