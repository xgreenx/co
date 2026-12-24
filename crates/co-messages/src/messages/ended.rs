//! The items that left the owner's list, each with what ended it.

use co_core::At;

use super::record::{Awaited, Ending, RunEnding};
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
