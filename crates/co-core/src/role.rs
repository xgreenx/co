//! The names the company's crates share: roles, what a company calls them, and the members that are no role's.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

pub use crate::company::PANEL;
use crate::company::{
    OWNER,
    OWNER_LOGIN,
    OWNER_NAME_WORD,
    OWNER_WORD,
};

/// The role that runs the company for the owner.
pub const MANAGER: &str = "manager";
/// The role that runs a task's rounds and merges.
pub const TEAM_LEAD: &str = "team-lead";
/// The role that writes code and reviews a peer's.
pub const DEVELOPER: &str = "developer";
/// The role that cuts releases and rolls them out.
pub const RELEASE_OPERATOR: &str = "release-operator";
/// The role that owns a task's design.
pub const ARCHITECT: &str = "architect";
/// The role that reviews for funds, keys and outside input.
pub const SECURITY_AUDITOR: &str = "security-auditor";
/// The role that reviews hot paths and limits.
pub const PERFORMANCE_ENGINEER: &str = "performance-engineer";
/// The address of whichever developer reviews next.
pub const REVIEWER: &str = "reviewer";
/// The role that owns a repo's code where no task does.
pub const CODE_OWNER: &str = "code-owner";
/// co-watch, as a message's sender.
pub const WATCHER: &str = "co-watch";

/// The roles co itself knows by these keys, whatever a company calls them.
const KNOWN: [&str; 9] = [
    MANAGER,
    TEAM_LEAD,
    DEVELOPER,
    RELEASE_OPERATOR,
    ARCHITECT,
    SECURITY_AUDITOR,
    PERFORMANCE_ENGINEER,
    REVIEWER,
    CODE_OWNER,
];

/// The key of a role, as the store holds it. It takes every text: a store of another company, or an old line, may hold
/// one that no settings name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RoleKey(String);

impl RoleKey {
    /// The key as the store spells it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether it is one of `group`.
    pub fn is_in(&self, group: &[String]) -> bool {
        group.contains(&self.0)
    }

    /// Whether a verdict in it counts for the review group `group`: it is one of the group, or the owner's, who speaks for
    /// each.
    pub fn meets(&self, group: &[String]) -> bool {
        self.0 == OWNER_WORD || self.is_in(group)
    }
}

impl From<&str> for RoleKey {
    fn from(key: &str) -> RoleKey {
        RoleKey(key.to_owned())
    }
}

impl PartialEq<str> for RoleKey {
    fn eq(&self, key: &str) -> bool {
        self.0 == key
    }
}

impl PartialEq<&str> for RoleKey {
    fn eq(&self, key: &&str) -> bool {
        self.0 == *key
    }
}

impl fmt::Display for RoleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A role `roles.toml` calls what it can't be called.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("role.{key} is called {called:?}{why}")]
pub(crate) struct BadRoleName {
    key: String,
    called: String,
    why: Unfit,
}

/// Why a role can't be called so.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
enum Unfit {
    /// No name a message can go to.
    #[error(": write lowercase letters, digits and dashes")]
    Form,
    /// The owner's name, or one co itself uses.
    #[error(", a name co keeps for itself: give it another")]
    Kept,
    /// The key of the role it holds, or what that one is called.
    #[error(", which names role.{0} too: give it another")]
    Taken(String),
}

/// The roles a company has: those `roles.toml` gives a prompt, whether or not a member holds one today.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompanyRoles {
    all: BTreeSet<String>,
    /// The positions its members' verdicts count for: a role on a company brief records none.
    reviewing: BTreeSet<String>,
}

impl CompanyRoles {
    /// The roles in `briefed`, each with whether it is on a company brief.
    pub fn of<'r>(briefed: impl IntoIterator<Item = (&'r str, bool)>) -> CompanyRoles {
        let mut roles = CompanyRoles::default();
        for (role, brief) in briefed {
            roles.all.insert(role.to_owned());
            if !brief {
                roles
                    .reviewing
                    .insert(CompanyRoles::position_of(role).to_owned());
            }
        }
        roles
    }

    /// The review position a member's verdict counts for: the reviewer card reviews as the peer developer.
    pub fn position_of(role: &str) -> &str {
        if role == REVIEWER { DEVELOPER } else { role }
    }

    /// Whether `role` is one co itself knows by its key.
    pub fn known(role: &str) -> bool {
        KNOWN.contains(&role)
    }

    /// Whether the company has `role`.
    pub fn has(&self, role: &str) -> bool {
        self.all.contains(role)
    }

    /// The positions that its members' verdicts count for, in their order.
    pub fn reviewing(&self) -> impl Iterator<Item = &str> {
        self.reviewing.iter().map(String::as_str)
    }

    /// Whether a verdict of one of its roles can meet `group`.
    pub fn gives(&self, group: &[String]) -> bool {
        group
            .iter()
            .any(|position| self.reviewing.contains(position))
    }

    /// The role that has `role`'s duties here: itself, or for one of co's own that the company lacks the manager. A
    /// missing reviewer's are the developer's, who reads a peer's pull request, where the company has one.
    pub fn holder<'r>(&self, role: &'r str) -> &'r str {
        if !CompanyRoles::known(role) || self.has(role) {
            role
        } else if role == REVIEWER && self.has(DEVELOPER) {
            DEVELOPER
        } else {
            MANAGER
        }
    }
}

/// What a company calls its roles. Settings and stores hold a role's key, whatever it is called; people and members
/// may write either, and read what it is called.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleNames(BTreeMap<String, Option<String>>);

impl RoleNames {
    /// The names of `roles`, what each is called by its key; refused where a name is not that of one role alone.
    pub(crate) fn of(
        roles: BTreeMap<String, Option<String>>,
    ) -> Result<RoleNames, BadRoleName> {
        for (key, called) in &roles {
            let Some(called) = called.as_ref().filter(|called| *called != key) else {
                continue;
            };
            let spelt = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            let names = |other: &str, its: &Option<String>| {
                other == called || its.as_ref() == Some(called)
            };
            let why = if !called.starts_with(spelt)
                || !called.chars().all(|c| spelt(c) || c == '-')
            {
                Unfit::Form
            } else if let Some((other, _)) = roles
                .iter()
                .find(|(other, its)| *other != key && names(other, its))
            {
                Unfit::Taken(other.clone())
            } else if KNOWN.contains(&called.as_str()) || RoleNames::is_kept(called) {
                Unfit::Kept
            } else {
                continue;
            };
            let (key, called) = (key.clone(), called.clone());
            return Err(BadRoleName { key, called, why });
        }
        Ok(RoleNames(roles))
    }

    /// Whether `name`, in any case, is the owner's, the panel's or co's own: no role and no member has it.
    pub fn is_kept(name: &str) -> bool {
        [OWNER_WORD, &OWNER, &OWNER_NAME_WORD, &PANEL, WATCHER]
            .into_iter()
            .chain(OWNER_LOGIN.get())
            .any(|kept| kept.eq_ignore_ascii_case(name))
    }

    /// The key of the role that `name` names, by its key or by what it is called; none where no role has it.
    pub fn key(&self, name: &str) -> Option<&str> {
        let named = |(key, called): &(&String, &Option<String>)| {
            *key == name || called.as_deref() == Some(name)
        };
        self.0.iter().find(named).map(|(key, _)| key.as_str())
    }

    /// What the role with `key` is called: the key itself where `roles.toml` names nothing else.
    pub fn called<'n>(&'n self, key: &'n str) -> &'n str {
        self.0.get(key).and_then(Option::as_deref).unwrap_or(key)
    }
}
