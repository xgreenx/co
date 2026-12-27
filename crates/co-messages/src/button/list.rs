//! Several buttons pressed at once: the press, and how far the list came.
//!
//! The daemon runs a list, so a page that closes changes nothing. One item runs at a time, in the order of the press.
//! At its turn an item is read from GitHub anew and runs only if its button still has the mark it was pressed at. At the
//! first one that is not done the list stops until the owner says how it goes on. Several lists run beside each other.

use std::collections::BTreeSet;

use co_core::At;
use serde::{
    Deserialize,
    Serialize,
};

use crate::button::{
    Mark,
    Stand,
};

mod order;

pub use order::{
    News,
    NotNow,
};

/// The most items of one list.
pub const MOST: usize = 32;

/// An item of a press on a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    /// Its number on the owner's list.
    pub item: u32,
    /// The mark its button had on the page.
    pub mark: Mark,
}

/// A press on several buttons at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListPress {
    /// The items, in the order they run.
    pub items: Vec<Pick>,
}

/// Why some items make no list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoList {
    /// None was chosen.
    #[error("no item was chosen")]
    Empty,
    /// More than [`MOST`] were.
    #[error("{0} items were chosen, at most {MOST} run in one list")]
    Many(usize),
    /// One stands in it twice.
    #[error("item {0} was chosen twice")]
    Twice(u32),
}

impl ListPress {
    /// Refused where its items make no list.
    pub fn check(&self) -> Result<(), NoList> {
        match self.items.len() {
            0 => return Err(NoList::Empty),
            many if many > MOST => return Err(NoList::Many(many)),
            _ => {}
        }
        let mut seen = BTreeSet::new();
        match self.items.iter().find(|pick| !seen.insert(pick.item)) {
            Some(twice) => Err(NoList::Twice(twice.item)),
            None => Ok(()),
        }
    }
}

/// An item of a pressed list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListItem {
    /// Its number on the owner's list.
    pub item: u32,
    /// The words of its button.
    pub words: String,
    /// The mark it was pressed at; at its turn it runs only if its button still has this one.
    pub mark: Mark,
    /// Where it stands: `listed` until its turn, and for good where the list ended before; `ready` where its button
    /// does something else since the press, with what it does now.
    pub stand: Stand,
}

/// How far a list came.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case", deny_unknown_fields)]
pub enum ListStand {
    /// It runs.
    Runs {
        /// The item whose turn it is. One the owner skipped may still run beside it.
        item: u32,
    },
    /// It waits until the owner says how it goes on.
    Stopped {
        /// Since when.
        at: At,
        /// The item that is not done.
        item: u32,
    },
    /// None of it runs any more.
    Ended {
        /// Since when.
        at: At,
    },
}

/// A list that was pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PressedList {
    /// Its number.
    pub list: u32,
    /// When it was pressed.
    pub at: At,
    /// How far it came.
    pub stand: ListStand,
    /// Its items, in the order they run.
    pub items: Vec<ListItem>,
}
