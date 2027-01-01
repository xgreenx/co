//! A plan row's owner cell as a type: who may take the row, or who took it.

use std::{
    fmt,
    sync::LazyLock,
};

use co_core::pattern;
use regex::Regex;
use thiserror::Error;

use super::label::without_parens;

/// The cell of a row that is free for a role: `free (developer)`.
static FREE: LazyLock<Regex> = pattern!(r"^free \(([\w-]+)\)$");
/// The cell `co take` writes: the taker's name and the cell it replaced, which an unassign puts back.
static TOOK: LazyLock<Regex> = pattern!(r"^([\w-]+) \(took; was (.+)\)$");
/// One name.
static NAME: LazyLock<Regex> = pattern!(r"^[\w-]+$");
/// What stands between two owners.
static BETWEEN: LazyLock<Regex> = pattern!(r"\s*[,+&/]\s*|\s+and\s+");

/// Whose a plan row is, as its owner cell says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnerCell<'c> {
    /// Free for each member of this role.
    Free(&'c str),
    /// Nobody took it, and it is meant for the member of this name, which is all the cell holds.
    Wish(&'c str),
    /// These alone: the name behind `only`, one with a note beside it, or several owners.
    Only(Vec<&'c str>),
    /// A member took it.
    Took {
        /// The member's name.
        by: &'c str,
        /// The cell that stood there before.
        was: &'c str,
    },
}

/// A cell that says in none of these forms whose its row is.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the owner cell {0:?} names no owner")]
pub struct NoOwner(String);

/// The part of an owner cell that gives its owners.
pub(crate) trait OwnPart {
    /// The text before its first `;`, or its first `:` that ends a word, with parenthesised text left out as notes.
    fn own_part(&self) -> String;
}

impl OwnPart for str {
    fn own_part(&self) -> String {
        let mut cell = without_parens(self.to_owned());
        let end = cell
            .char_indices()
            .find(|&(at, c)| {
                c == ';'
                    || c == ':'
                        && cell[at + 1..]
                            .chars()
                            .next()
                            .is_none_or(char::is_whitespace)
            })
            .map_or(cell.len(), |(at, _)| at);
        cell.truncate(end);
        cell
    }
}

impl OwnerCell<'_> {
    /// Whether the member called `name` begins the row with a take: the one it is meant for, or the only one who may.
    pub fn begun_by(&self, name: &str) -> bool {
        match self {
            OwnerCell::Wish(one) => *one == name,
            OwnerCell::Only(names) => *names == [name],
            OwnerCell::Free(_) | OwnerCell::Took { .. } => false,
        }
    }
}

impl<'c> OwnerCell<'c> {
    /// The names of the members it is meant for, while nobody took the row.
    pub(crate) fn meant_for(self) -> Vec<&'c str> {
        match self {
            OwnerCell::Wish(name) => vec![name],
            OwnerCell::Only(names) => names,
            OwnerCell::Free(_) | OwnerCell::Took { .. } => Vec::new(),
        }
    }
}

impl<'c> TryFrom<&'c str> for OwnerCell<'c> {
    type Error = NoOwner;

    fn try_from(cell: &'c str) -> Result<OwnerCell<'c>, NoOwner> {
        if let Some((_, [role])) = FREE.captures(cell).map(|found| found.extract()) {
            return Ok(OwnerCell::Free(role));
        }
        if let Some((_, [by, was])) = TOOK.captures(cell).map(|found| found.extract()) {
            return Ok(OwnerCell::Took { by, was });
        }
        if NAME.is_match(cell) {
            return Ok(OwnerCell::Wish(cell));
        }
        let part = cell.own_part();
        let part = part.trim();
        let part = part.strip_prefix("only ").unwrap_or(part);
        let held = |name: &str| {
            let at = cell.find(name).filter(|_| NAME.is_match(name))?;
            cell.get(at..at + name.len())
        };
        let names: Option<Vec<&str>> = BETWEEN.split(part).map(held).collect();
        let names = names.filter(|_| !cell.starts_with("free ("));
        names
            .map(OwnerCell::Only)
            .ok_or_else(|| NoOwner(cell.to_owned()))
    }
}

impl fmt::Display for OwnerCell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OwnerCell::Free(role) => write!(f, "free ({role})"),
            OwnerCell::Wish(name) => f.write_str(name),
            OwnerCell::Only(names) => write!(f, "only {}", names.join(", ")),
            OwnerCell::Took { by, was } => write!(f, "{by} (took; was {was})"),
        }
    }
}
