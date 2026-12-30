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
    /// The action that its chat ran, whose conversation holds what it was shown; none while it ran none. Of several there is a
    /// line each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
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
    /// By the member's session.
    members: HashMap<String, Marks>,
    /// How many lines were read.
    lines: usize,
}

/// How far one member was shown them.
#[derive(Clone, Debug)]
struct Marks {
    /// Its last line.
    last: DecisionsShown,
    /// How far the conversation of each action holds those wider than for one task, by the action's place.
    wide: HashMap<String, WideMark>,
}

/// How far a conversation holds those wider than for one task.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WideMark {
    /// Which line of the log says it.
    pub(crate) line: usize,
    /// How many lines the decisions log had.
    pub(crate) up_to: u64,
}

impl ShownTo {
    /// Takes a line of the log.
    pub(crate) fn take(&mut self, shown: &DecisionsShown) {
        self.lines += 1;
        let marks = self
            .members
            .entry(shown.member.clone())
            .or_insert_with(|| Marks {
                last: shown.clone(),
                wide: HashMap::new(),
            });
        marks.last = shown.clone();
        if let (Some(action), Some(up_to)) = (&shown.action, shown.wide) {
            let line = self.lines;
            marks.wide.insert(action.place(), WideMark { line, up_to });
        }
    }

    /// The last line of `member`.
    pub(crate) fn last(&self, member: &str) -> Option<&DecisionsShown> {
        self.members.get(member).map(|marks| &marks.last)
    }

    /// How far the conversation of `action` holds those wider than for one task, for `member` who goes on in it: as they were
    /// shown them there, else as another member was, but no further than `member` heard anywhere, for it may be another
    /// conversation. None where no line tells it.
    pub(crate) fn wide_at(&self, member: &str, action: &Action) -> Option<WideMark> {
        let place = action.place();
        let at = |marks: &Marks| marks.wide.get(&place).copied();
        let own = self.members.get(member);
        own.and_then(at).or_else(|| {
            let others = self.members.values().filter_map(at);
            let newest = others.max_by_key(|mark| mark.line)?;
            let heard = own.and_then(|marks| marks.last.wide);
            Some(WideMark {
                up_to: heard.map_or(newest.up_to, |heard| heard.min(newest.up_to)),
                ..newest
            })
        })
    }
}
