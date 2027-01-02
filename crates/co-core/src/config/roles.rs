//! `roles.toml`: the settings of a role that decide how its members' sessions run and what they may record.

use std::collections::BTreeMap;

use serde::{
    Deserialize,
    Serialize,
};

use thiserror::Error;

use crate::role::{
    BadRoleName,
    RoleNames,
};

/// `roles.toml` as written.
#[derive(Deserialize)]
struct RolesFile {
    #[serde(default)]
    common: Common,
    role: BTreeMap<String, RolePrompt>,
}

/// `[common]`, what holds for every role.
#[derive(Default, Deserialize)]
struct Common {
    compact_at: Option<u64>,
    review_compact_at: Option<u64>,
}

/// Why `roles.toml` is refused as a whole.
#[derive(Debug, Error)]
pub(crate) enum BadRoles {
    /// What a role is called.
    #[error(transparent)]
    Name(#[from] BadRoleName),
    /// A size that Claude Code does not take.
    #[error(
        "`compact_at` of `[common]` is {0}: Claude Code takes {least} tokens or more",
        least = Compaction::LEAST
    )]
    Small(u64),
    /// A role's own number, with none for the others.
    #[error(
        "`compact_at` of role {0} needs one in `[common]`, which every session starts with"
    )]
    Alone(String),
    /// A review's number, with none for the others or a smaller one.
    #[error(
        "`review_compact_at` of `[common]` is {0}: it needs a `compact_at` there, which is no larger"
    )]
    Review(u64),
    /// A role's own number so small that a compaction would leave the conversation above it.
    #[error("`compact_at` of role {role} is {own}: {least} tokens or more", least = Compaction::LEAST)]
    SmallOwn {
        /// The role.
        role: String,
        /// Its number.
        own: u64,
    },
}

/// `roles.toml`'s role prompts, by role, and what the company calls each role.
#[derive(Deserialize)]
#[serde(try_from = "RolesFile")]
pub(crate) struct Roles {
    pub(crate) role: BTreeMap<String, RolePrompt>,
    pub(crate) names: RoleNames,
    /// The context in tokens at which a session compacts itself; none leaves it to Claude Code.
    pub(crate) compact_at: Option<u64>,
    /// The same for one that holds a review; none leaves it at that of every session.
    pub(crate) review_compact_at: Option<u64>,
}

impl TryFrom<RolesFile> for Roles {
    type Error = BadRoles;

    fn try_from(RolesFile { common, role }: RolesFile) -> Result<Roles, BadRoles> {
        if let Some(small) = common.compact_at.filter(|&at| at < Compaction::LEAST) {
            return Err(BadRoles::Small(small));
        }
        let of_review = common.review_compact_at;
        if let Some(review) =
            of_review.filter(|&at| common.compact_at.is_none_or(|all| at < all))
        {
            return Err(BadRoles::Review(review));
        }
        for (key, prompt) in &role {
            match (prompt.compact_at, common.compact_at) {
                (Some(_), None) => return Err(BadRoles::Alone(key.clone())),
                (Some(own), _) if own < Compaction::LEAST => {
                    return Err(BadRoles::SmallOwn {
                        role: key.clone(),
                        own,
                    });
                }
                _ => {}
            }
        }
        let called = role
            .iter()
            .map(|(key, prompt)| (key.clone(), prompt.called.clone()));
        let names = RoleNames::of(called.collect())?;
        Ok(Roles {
            role,
            names,
            compact_at: common.compact_at,
            review_compact_at: common.review_compact_at,
        })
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
    /// The context at which its members' conversations are compacted, where that is not the one of `[common]`. A smaller one holds
    /// for all but those of a review.
    pub(crate) compact_at: Option<u64>,
    #[serde(flatten)]
    pub(crate) settings: RoleSettings,
}

impl RolePrompt {
    /// Whether it is a company brief, not the owner's card.
    pub(crate) fn briefed(&self) -> bool {
        self.brief.as_deref().is_some_and(|brief| !brief.is_empty())
    }
}

/// When the conversations of a role are compacted, in tokens of context: by Claude Code at the window, in the middle of a turn
/// too, later for a role with a higher size of its own or for a review, and by co for a role with a lower size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compaction {
    /// The window every session starts with, whatever its role.
    pub window: u64,
    /// The size a conversation of the role is compacted at.
    pub at: u64,
    /// The size of one that holds a review, which has room for the whole change: never smaller than the window or the role's.
    pub review: u64,
}

impl Compaction {
    /// The variable that gives a session its window. It goes before each settings file's.
    pub const VARIABLE: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
    /// The smallest window that Claude Code takes from it.
    pub const LEAST: u64 = 100_000;

    /// The same for a conversation that holds a review.
    pub fn of_review(self) -> Compaction {
        Compaction {
            at: self.review,
            ..self
        }
    }

    /// The size at which Claude Code compacts one, in the middle of a turn too. What co begins at a lower size waits for the
    /// end of a turn.
    pub fn by_claude(&self) -> u64 {
        self.at.max(self.window)
    }

    /// Whether Claude Code compacts a conversation of `tokens` soon: nine tenths of that size are full.
    pub fn is_near(&self, tokens: u64) -> bool {
        tokens >= self.by_claude() / 10 * 9
    }

    /// Whether what a conversation of about `tokens` is for decides when it is compacted: one of a review goes on where one of
    /// work does not.
    pub fn goes_by_use(&self, tokens: u64) -> bool {
        self.review > self.at && self.fills_window(tokens)
    }

    /// Whether a compaction that Claude Code begins waits: only for a size above the window, of which the last call `read` less.
    /// Claude Code counts what came since too and begins some ten thousand tokens under the window. Where the conversation, of
    /// `about` so many, does not fill the window, the compaction comes from a model with a smaller context, which would overflow.
    pub fn waits(&self, read: u64, about: u64) -> bool {
        self.at > self.window && read < self.at && self.fills_window(about)
    }

    /// Whether `tokens` are as many as a conversation holds that Claude Code compacts for its window: three quarters of it, which
    /// leaves room for a wrong estimate.
    fn fills_window(&self, tokens: u64) -> bool {
        tokens >= self.window / 4 * 3
    }

    /// Whether co begins one at `tokens`, between two turns: for a role with a size under the window, and for a session that
    /// started with a larger window than the settings name now.
    pub fn is_due(&self, tokens: u64) -> bool {
        tokens > self.at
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
