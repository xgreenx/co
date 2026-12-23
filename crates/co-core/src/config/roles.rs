//! `roles.toml`: the settings of a role that decide how its members' sessions run and what they may record.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// `roles.toml`'s role prompts, by role.
#[derive(Deserialize)]
pub(crate) struct Roles {
    pub(crate) role: BTreeMap<String, RolePrompt>,
}

/// A role prompt: the owner's card, or a company brief, when the role's weekly run falls due if it has one, and its
/// settings.
#[derive(Deserialize)]
pub(crate) struct RolePrompt {
    #[serde(default)]
    pub(crate) brief: Option<String>,
    #[serde(default)]
    pub(crate) every: Option<String>,
    #[serde(flatten)]
    pub(crate) settings: RoleSettings,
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

/// The effort as `claude --effort` takes it.
impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        })
    }
}
