//! Who has yet to say that a decision of the owner covers a change, counted one way for its merge, its state and its
//! reviewers' calls.

use std::fmt;

use co_core::{
    ARCHITECT,
    CompanyRoles,
    Decision,
    DecisionId,
    SECURITY_AUDITOR,
    Sha,
    Subject,
    Verdict,
    company::OWNER,
};
use indexmap::IndexMap;

use super::Task;
use crate::called::called;

/// The roles that say whether a decision covers a change.
const ROLES: [&str; 2] = [ARCHITECT, SECURITY_AUDITOR];

/// A role that lacks an approve which names the owner's decision at the commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uncovered {
    /// The role.
    pub role: &'static str,
    /// What each of its members said instead, in the order they first spoke.
    pub said: Vec<Instead>,
}

/// A member's last verdict that says of no decision that it covers the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instead {
    /// Who gave it.
    pub by: String,
    /// Why it says so of none.
    pub why: Lacks,
}

/// What keeps a verdict from saying that a decision covers the change at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lacks {
    /// Its giver wrote the change.
    Own,
    /// It asks for changes.
    Changes,
    /// It judged another commit.
    Elsewhere,
    /// It says that the decision does not cover the change.
    Denied,
    /// It names these decisions; none where it names none.
    Names(Vec<String>),
}

/// What an architect and a security auditor are asked of a decision that does not name the request it lets merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordAsked(pub DecisionId);

impl WordAsked {
    /// Whether `role` is asked for it.
    pub fn of(role: &str) -> bool {
        ROLES.contains(&role)
    }
}

impl fmt::Display for WordAsked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let WordAsked(id) = self;
        write!(
            f,
            "it is to merge by {OWNER}'s decision {id}, which does not name it: `co decision show {id}` has the words. Where \
             they cover all that the change does, approve with `--checks {}{id}`. Where they do not, approve with `--checks {}{id}` \
             and say in your review what they lack.",
            Verdict::COVERS,
            Verdict::NOT_COVERED
        )
    }
}

impl fmt::Display for Lacks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lacks::Own => f.write_str("is its author"),
            Lacks::Changes => f.write_str("asks for changes"),
            Lacks::Elsewhere => f.write_str("approves another commit"),
            Lacks::Denied => f.write_str("says that it does not cover the change"),
            Lacks::Names(ids) if ids.is_empty() => f.write_str("names no decision"),
            Lacks::Names(ids) => write!(f, "names {}", ids.join(", ")),
        }
    }
}

impl fmt::Display for Uncovered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let said: Vec<String> = self
            .said
            .iter()
            .map(|Instead { by, why }| format!("{by} {why}"))
            .collect();
        let role = called(self.role);
        match said.is_empty() {
            true => write!(f, "{role}: nobody reviewed it"),
            false => write!(f, "{role}: {}", said.join(", ")),
        }
    }
}

impl Uncovered {
    /// Whether one of its members says that the decision does not cover the change.
    pub fn is_denied(&self) -> bool {
        self.said.iter().any(|one| one.why == Lacks::Denied)
    }
}

impl Lacks {
    /// What keeps `verdict`, its giver's `own` or not, from naming `id` at `sha`; none where it does.
    fn of(verdict: &Verdict, own: bool, sha: &Sha, id: DecisionId) -> Option<Lacks> {
        if own {
            return Some(Lacks::Own);
        }
        let here = verdict.sha.as_ref() == Some(sha);
        // A no counts whether its giver approves the rest or asks for changes.
        if here && Verdict::denies(&verdict.checks, id) {
            return Some(Lacks::Denied);
        }
        if verdict.decision != Decision::Approve {
            return Some(Lacks::Changes);
        }
        if !here {
            return Some(Lacks::Elsewhere);
        }
        if Verdict::covers(&verdict.checks, id) {
            return None;
        }
        let named = verdict
            .checks
            .iter()
            .filter_map(|check| check.strip_prefix(Verdict::COVERS));
        Some(Lacks::Names(named.map(str::to_owned).collect()))
    }
}

impl Task {
    /// The roles of the company that lack an approve of `on` at `sha` which names the owner's decision `id`: an architect
    /// and a security auditor each say there that its words cover what the change does. A company without one of the two
    /// asks the other alone. The last yes or no of a role at `sha` is the role's. `own` tells whose approve is no word of
    /// another: the author's. One given beside the seats says nothing here.
    pub fn uncovered(
        &self,
        on: &Subject,
        (sha, id): (&Sha, DecisionId),
        roles: &CompanyRoles,
        own: impl Fn(&str) -> bool,
    ) -> Vec<Uncovered> {
        let thread = self.thread(on);
        let last: IndexMap<(&str, &str), &Verdict> = thread
            .iter()
            .filter_map(|entry| {
                let verdict = entry.counted()?;
                let member = self.member_id(&entry.event.session);
                Some(((member, verdict.role.as_str()), verdict))
            })
            .collect();
        let asked = ROLES.into_iter().filter(|role| roles.has(role));
        asked
            .filter_map(|role| {
                let given = last.iter().filter(|((_, by), _)| *by == role);
                let words: Vec<_> = given
                    .map(|((member, _), verdict)| {
                        let by = self.reviewer(member, verdict).to_owned();
                        (by, Lacks::of(verdict, own(member), sha, id))
                    })
                    .collect();
                let covers = thread.iter().rev().find_map(|entry| {
                    let verdict = entry.counted().filter(|one| one.role == role)?;
                    let member = self.member_id(&entry.event.session);
                    match Lacks::of(verdict, own(member), sha, id) {
                        None => Some(true),
                        Some(Lacks::Denied) => Some(false),
                        Some(_) => None,
                    }
                });
                if covers == Some(true) && words.iter().any(|(_, why)| why.is_none()) {
                    return None;
                }
                let said = words
                    .into_iter()
                    .filter_map(|(by, why)| Some(Instead { by, why: why? }))
                    .collect();
                Some(Uncovered { role, said })
            })
            .collect()
    }
}
