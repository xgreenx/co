//! How far each member was shown the owner's decisions.

use std::collections::HashMap;

use co_core::At;
use co_ledger::decisions::{
    OwnRows,
    Since,
};
use co_store::action::Action;
use serde::{
    Deserialize,
    Serialize,
};

/// A member was shown the decisions that hold for its open rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionsShown {
    /// The member's session.
    pub member: String,
    /// How many lines the decisions log had.
    pub up_to: u64,
    /// The open rows the member owned.
    pub rows: OwnRows,
    /// How many lines the decisions log had when it last heard of those that hold wider than for one task; none before it
    /// ever did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wide: Option<u64>,
    /// What keeps the conversation that it was shown them in ([`Action::keeper`]); none for a chat that keeps one conversation for
    /// all it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_by: Option<Action>,
    /// When that conversation began empty; none where the staff log does not tell it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began: Option<At>,
    /// When.
    pub at: At,
}

impl DecisionsShown {
    /// What the member was shown.
    pub fn since(&self) -> Since<'_> {
        Since {
            up_to: self.up_to,
            rows: &self.rows,
        }
    }
}

/// How far each member was shown them, by its lines.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShownTo {
    /// The last line of each member, by its session.
    members: HashMap<String, DecisionsShown>,
    /// The last line of each conversation, by the place of what keeps it.
    conversations: HashMap<String, DecisionsShown>,
}

impl ShownTo {
    /// Takes a line of the log.
    pub(crate) fn take(&mut self, shown: &DecisionsShown) {
        if let Some(keeper) = &shown.kept_by {
            self.conversations.insert(keeper.place(), shown.clone());
        }
        self.members.insert(shown.member.clone(), shown.clone());
    }

    /// The last line of `member`.
    pub(crate) fn last(&self, member: &str) -> Option<&DecisionsShown> {
        self.members.get(member)
    }

    /// How far the conversation that `keeper` keeps and that `began` then holds those wider than for one task, for `member` who
    /// goes on in it. What
    /// another member was shown there counts no further than `member` heard anywhere, for it may be another conversation. None
    /// where no line tells it.
    pub(crate) fn wide_in(
        &self,
        member: &str,
        (keeper, began): (&Action, Option<At>),
    ) -> Option<u64> {
        let told = self.conversations.get(&keeper.place());
        let told = told.filter(|told| told.began == began)?;
        match told.member == member {
            true => told.wide,
            false => told.wide.min(self.last(member)?.wide),
        }
    }
}
