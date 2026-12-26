//! limits.toml: what a member never takes, beside its role, and which asks are their reader's alone.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::MemberName;
use crate::subject::{PullRequestRef, Repo};

/// What the members never take, as limits.toml lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaffLimits {
    /// The words of an ask that nobody but its reader is offered.
    #[serde(default)]
    pub alone: Alone,
    /// The limits, in the file's order.
    #[serde(default, rename = "limit")]
    pub limits: Vec<Limit>,
}

/// Words that make an ask its reader's alone, whether in capitals or small letters: on funds, or on what lies in a place
/// closed to most members.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Alone(pub Vec<String>);

/// What holds where the file lists none.
impl Default for Alone {
    fn default() -> Alone {
        let words = [
            "fund",
            "funds",
            "credential",
            "credentials",
            "password",
            "passwords",
            "passkey",
            "passkeys",
            "secret",
            "secrets",
            "private key",
            "private keys",
        ];
        Alone(words.map(str::to_owned).to_vec())
    }
}

impl Alone {
    /// Whether `text` holds one of them, whole.
    pub fn named_in(&self, text: &str) -> bool {
        let spaced = |text: &str| {
            let text = text.to_lowercase();
            let words = text
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty());
            format!(" {} ", words.collect::<Vec<_>>().join(" "))
        };
        let said = spaced(text);
        self.0.iter().any(|word| said.contains(&spaced(word)))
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
    /// A review seat on a pull request.
    Seat(&'a PullRequestRef),
    /// A plan row that works in these repositories, as its task names them.
    Row(&'a [String]),
}

/// A member its limit kept from a piece of work, and the limit in words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassedOver {
    /// The member.
    pub name: MemberName,
    /// What it never takes and why, as [`Limit`] prints it.
    pub limit: String,
}

impl StaffLimits {
    /// The limits of the member `name`.
    pub fn of(&self, name: &str) -> impl Iterator<Item = &Limit> {
        self.limits.iter().filter(move |limit| limit.member.as_str() == name)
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
            (Never::Anything, _) => true,
            (Never::Reviews, Work::Message(text)) => PullRequestRef::linked(text).next().is_some(),
            (Never::Reviews, Work::Seat(_)) => true,
            (Never::Reviews, Work::Row(_)) => false,
            (Never::Repos(repos), Work::Message(text)) => repos.iter().any(|repo| repo.named_in(text)),
            (Never::Repos(repos), Work::Seat(pr)) => repos.contains(&pr.repo),
            (Never::Repos(repos), Work::Row(works)) => repos
                .iter()
                .any(|repo| works.iter().any(|work| work.eq_ignore_ascii_case(repo.as_str()))),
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
