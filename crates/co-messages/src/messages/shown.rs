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
    /// The action that its chat ran, whose conversation holds what it was shown; none while it ran none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// What its chat ran beside that, in the same conversation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beside: Vec<Action>,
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

    /// All that its chat ran.
    pub fn runs(&self) -> impl Iterator<Item = &Action> {
        self.action.iter().chain(&self.beside)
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
        if let Some(up_to) = shown.wide {
            let line = self.lines;
            let places = shown.runs().map(Action::place);
            let mark = WideMark { line, up_to };
            marks.wide.extend(places.map(|place| (place, mark)));
        }
    }

    /// The last line of `member`.
    pub(crate) fn last(&self, member: &str) -> Option<&DecisionsShown> {
        self.members.get(member).map(|marks| &marks.last)
    }

    /// How far the conversation of `action` holds those wider than for one task, by the newest line of a member that `is_there`
    /// says was shown them in it; none where no line tells it.
    pub(crate) fn wide_at(
        &self,
        action: &Action,
        is_there: impl Fn(&str) -> bool,
    ) -> Option<WideMark> {
        let place = action.place();
        let marks = self.members.iter().filter_map(|(member, marks)| {
            let mark = marks.wide.get(&place)?;
            is_there(member).then_some(*mark)
        });
        marks.max_by_key(|mark| mark.line)
    }
}
