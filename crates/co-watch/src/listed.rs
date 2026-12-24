//! The start of a list that a message names.

use std::fmt;

/// The first `MOST` of a list, and how many more it has.
pub struct FirstFew<const MOST: usize> {
    pub(crate) shown: Vec<String>,
    more: usize,
}

impl<const MOST: usize> FirstFew<MOST> {
    /// Of `all`, in their order.
    pub fn of(all: impl IntoIterator<Item = String>) -> FirstFew<MOST> {
        let mut rest = all.into_iter();
        let shown = rest.by_ref().take(MOST).collect();
        FirstFew {
            shown,
            more: rest.count(),
        }
    }
}

impl<const MOST: usize> fmt::Display for FirstFew<MOST> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown.join(", "))?;
        match self.more {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}
