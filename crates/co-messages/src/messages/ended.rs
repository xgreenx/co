//! The items that left the owner's list, each with what ended it.

use co_core::{
    At,
    PullRequestRef,
};

use super::record::{
    Awaited,
    Ending,
    RunEnding,
};
use crate::button::Act;

/// An item that left the owner's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedItem {
    /// The item as it last stood there.
    pub item: Awaited,
    /// When what ended it came.
    pub at: At,
    /// What ended it.
    pub by: EndedBy,
}

impl EndedItem {
    /// The pull request whose merge ended it.
    pub fn merged(&self) -> Option<&PullRequestRef> {
        match &self.by {
            EndedBy::Item(Ending::Merged(_)) => self.item.link.as_ref(),
            EndedBy::Press(Act::Merge { pr, .. }) => Some(pr),
            EndedBy::Item(_) | EndedBy::Run(_) | EndedBy::Press(_) => None,
        }
    }

    /// How its workflow run ended, in GitHub's word.
    pub fn conclusion(&self) -> Option<&str> {
        match &self.by {
            EndedBy::Run(RunEnding::Ended(how)) => Some(how),
            EndedBy::Item(_) | EndedBy::Run(_) | EndedBy::Press(_) => None,
        }
    }
}

/// What ended an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndedBy {
    /// Its pull request, or the manager took it off.
    Item(Ending),
    /// Its workflow run.
    Run(RunEnding),
    /// Its button was pressed and did this act, the last one of it.
    Press(Act),
}
