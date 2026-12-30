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
pub(crate) struct ShownTo(HashMap<String, Marks>);

/// How far one member was shown them.
#[derive(Clone, Debug)]
struct Marks {
    /// Its last line.
    last: DecisionsShown,
    /// How far the conversation of each action holds those wider than for one task, by the action's place.
    wide: HashMap<String, u64>,
}

impl ShownTo {
    /// Takes a line of the log.
    pub(crate) fn take(&mut self, shown: &DecisionsShown) {
        let marks = self.0.entry(shown.member.clone()).or_insert_with(|| Marks {
            last: shown.clone(),
            wide: HashMap::new(),
        });
        marks.last = shown.clone();
        if let Some(wide) = shown.wide {
            let places = shown.runs().map(Action::place);
            marks.wide.extend(places.map(|place| (place, wide)));
        }
    }

    /// The last line of `member`.
    pub(crate) fn last(&self, member: &str) -> Option<&DecisionsShown> {
        self.0.get(member).map(|marks| &marks.last)
    }

    /// How far the conversation of `action` holds those wider than for one task, as `member` was shown them; none where no
    /// line tells it.
    pub(crate) fn wide_at(&self, member: &str, action: &Action) -> Option<u64> {
        self.0.get(member)?.wide.get(&action.place()).copied()
    }
}
