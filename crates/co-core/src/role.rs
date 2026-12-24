//! The names the company's crates share: roles, what a company calls them, and the members that are no role's.

use std::collections::BTreeMap;

use thiserror::Error;

pub use crate::company::PANEL;
use crate::company::{OWNER_LOGIN, OWNER_WORD};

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

/// Why a role can't be called what `roles.toml` calls it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(crate) enum BadRoleName {
    /// No name a message can go to.
    #[error("role.{key} is called {called:?}: write lowercase letters, digits and dashes")]
    Form {
        /// The role's key.
        key: String,
        /// What it is called.
        called: String,
    },
    /// The owner's name, or one co itself uses.
    #[error("role.{key} is called {called:?}, a name co keeps for itself: give it another")]
    Kept {
        /// The role's key.
        key: String,
        /// What it is called.
        called: String,
    },
    /// Another role's key, or what that one is called.
    #[error("role.{key} is called {called:?}, which names role.{other} too: give it another")]
    Taken {
        /// The role's key.
        key: String,
        /// What it is called.
        called: String,
        /// The key of the other role.
        other: String,
    },
}

/// What a company calls its roles. Settings and stores hold a role's key, whatever it is called; people and members
/// may write either, and read what it is called.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleNames(BTreeMap<String, Option<String>>);

impl RoleNames {
    /// The names of `roles`, what each is called by its key; refused where a name is not that of one role alone.
    pub(crate) fn of(roles: BTreeMap<String, Option<String>>) -> Result<RoleNames, BadRoleName> {
        for (key, called) in &roles {
            let Some(called) = called.as_ref().filter(|called| *called != key) else {
                continue;
            };
            let (role, name) = (key.clone(), called.clone());
            let spelt = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            if !called.starts_with(spelt) || !called.chars().all(|c| spelt(c) || c == '-') {
                return Err(BadRoleName::Form {
                    key: role,
                    called: name,
                });
            }
            let names = |other: &str, its: &Option<String>| other == called || its.as_ref() == Some(called);
            if let Some((other, _)) = roles.iter().find(|(other, its)| *other != key && names(other, its)) {
                let other = other.clone();
                return Err(BadRoleName::Taken {
                    key: role,
                    called: name,
                    other,
                });
            }
            if KNOWN.contains(&called.as_str())
                || [OWNER_WORD, &OWNER_LOGIN, &PANEL, WATCHER].contains(&called.as_str())
            {
                return Err(BadRoleName::Kept {
                    key: role,
                    called: name,
                });
            }
        }
        Ok(RoleNames(roles))
    }

    /// The key of the role that `name` names, by its key or by what it is called; none where no role has it.
    pub fn key(&self, name: &str) -> Option<&str> {
        let named = |(key, called): &(&String, &Option<String>)| *key == name || called.as_deref() == Some(name);
        self.0.iter().find(named).map(|(key, _)| key.as_str())
    }

    /// What the role with `key` is called: the key itself where `roles.toml` names nothing else.
    pub fn called<'n>(&'n self, key: &'n str) -> &'n str {
        self.0.get(key).and_then(Option::as_deref).unwrap_or(key)
    }
}
