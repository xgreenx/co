//! The standing members as review seats fall to them.

use co_core::{Group, PullRequestRef, StaffLimits, Work};

/// The standing members a review seat falls to where its task has no member for it.
#[derive(Clone, Debug, Default)]
pub struct Seating {
    /// The members.
    pub sitters: Vec<Sitter>,
    /// What they never take.
    pub limits: StaffLimits,
}

/// A standing member, and the review position its verdict counts for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sitter {
    /// Its session.
    pub session: String,
    /// Its name.
    pub name: String,
    /// Its position.
    pub position: String,
}

impl Seating {
    /// The sessions of the members whose position is in `group` and that take a seat on the pull request at `url`.
    pub fn takers<'a>(&'a self, url: &str, group: &'a Group) -> impl Iterator<Item = &'a str> {
        let pr: Option<PullRequestRef> = url.parse().ok();
        self.sitters
            .iter()
            .filter(|sitter| group.contains(&sitter.position))
            .filter(move |sitter| {
                pr.as_ref()
                    .is_none_or(|pr| self.limits.over(&sitter.name, Work::Seat(pr)).is_none())
            })
            .map(|sitter| sitter.session.as_str())
    }
}
