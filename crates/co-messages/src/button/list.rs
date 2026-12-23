//! Several buttons pressed at once: what the owner reads before, the press, and how far the list came.
//!
//! The daemon runs a list, so a page that closes changes nothing. One item runs at a time, in the order of the press.
//! At its turn an item is read from GitHub anew and runs only if it still has the mark it was read at. At the first
//! one that is not done the list stops until the owner says how it goes on.

use std::collections::BTreeSet;

use co_core::At;
use serde::{Deserialize, Serialize};

use crate::button::{Mark, Shown, Stand};

mod order;

pub use order::{News, NotNow};

/// The most items of one list.
pub const MOST: usize = 32;

/// An item the owner chose, as it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chosen {
    /// Its number on the owner's list.
    pub item: u32,
    /// All of it; its own second question is part of the list's.
    pub shown: Shown,
}

/// All the owner reads before a list is pressed: the second question that names every item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListShown {
    /// The question.
    again: String,
    /// What it asks for, in the order it runs.
    items: Vec<Chosen>,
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

impl ListShown {
    /// The question for `items`, which run in this order.
    pub fn of(items: Vec<Chosen>) -> Result<ListShown, NoList> {
        let again = match items.len() {
            0 => return Err(NoList::Empty),
            1 => "Run this one?".to_owned(),
            many if many > MOST => return Err(NoList::Many(many)),
            many => format!("Run these {many}, one after the other, in this order?"),
        };
        let mut seen = BTreeSet::new();
        if let Some(twice) = items.iter().find(|chosen| !seen.insert(chosen.item)) {
            return Err(NoList::Twice(twice.item));
        }
        Ok(ListShown { again, items })
    }

    /// Its mark: another one as soon as any part of any item, or their order, differs.
    pub fn mark(&self) -> Result<Mark, serde_json::Error> {
        Mark::of(self)
    }
}

/// A list the owner can press now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyList {
    /// What the owner reads.
    pub shown: ListShown,
    /// Its mark.
    pub mark: Mark,
}

/// A press on a list: the owner's yes to its question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListPress {
    /// The items' numbers, in the order they run.
    pub items: Vec<u32>,
    /// The mark of the [`ListShown`] the owner read.
    pub mark: Mark,
}

/// An item of a pressed list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListItem {
    /// Its number on the owner's list.
    pub item: u32,
    /// The words of its button.
    pub words: String,
    /// The mark it was read at; at its turn it runs only if it still has this one.
    pub mark: Mark,
    /// Where it stands: `listed` until its turn, and for good where the list ended before; `ready` where it has changed
    /// since the owner read it, with what it is now.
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
