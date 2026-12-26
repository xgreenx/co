//! `roles.toml`: the settings of a role that decide how its members' sessions run and what they may record.

use std::collections::BTreeMap;

use serde::{
    Deserialize,
    Serialize,
};

use crate::role::{
    BadRoleName,
    RoleNames,
};

/// `roles.toml` as written.
#[derive(Deserialize)]
struct RolesFile {
    role: BTreeMap<String, RolePrompt>,
}

/// `roles.toml`'s role prompts, by role, and what the company calls each role.
#[derive(Deserialize)]
#[serde(try_from = "RolesFile")]
pub(crate) struct Roles {
    pub(crate) role: BTreeMap<String, RolePrompt>,
    pub(crate) names: RoleNames,
}

impl TryFrom<RolesFile> for Roles {
    type Error = BadRoleName;

    fn try_from(RolesFile { role }: RolesFile) -> Result<Roles, BadRoleName> {
        let called = role
            .iter()
            .map(|(key, prompt)| (key.clone(), prompt.called.clone()));
        let names = RoleNames::of(called.collect())?;
        Ok(Roles { role, names })
    }
}

/// A role prompt: the owner's card, or a company brief, when the role's weekly run falls due if it has one, and its
/// settings.
#[derive(Deserialize)]
pub(crate) struct RolePrompt {
    /// What people and members call the role, where that is not its key.
    called: Option<String>,
    #[serde(default)]
    pub(crate) brief: Option<String>,
    #[serde(default)]
    pub(crate) every: Option<String>,
    #[serde(flatten)]
    pub(crate) settings: RoleSettings,
}

impl RolePrompt {
    /// Whether it is a company brief, not the owner's card.
    pub(crate) fn briefed(&self) -> bool {
        self.brief.as_deref().is_some_and(|brief| !brief.is_empty())
    }
}

/// What `roles.toml` sets for a role; one it leaves out has its default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RoleSettings {
    /// The effort its members' sessions run at.
    pub effort: Effort,
    /// Whether their sessions load the user's own MCP servers, beside those of `wake.toml`.
    pub user_servers: bool,
    /// Whether they may write a knowledge record.
    pub records: bool,
}

/// An effort `claude --effort` takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// `low`.
    Low,
    /// `medium`, that of a role which names none.
    #[default]
    Medium,
    /// `high`.
    High,
    /// `xhigh`.
    Xhigh,
    /// `max`.
    Max,
}

crate::named!(Effort);
