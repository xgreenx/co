//! The start of a list that a message names.

use std::fmt;

/// The first `MOST` of a list, and how many more it has.
pub(crate) struct Listed<const MOST: usize> {
    pub(crate) shown: Vec<String>,
    more: usize,
}

impl<const MOST: usize> Listed<MOST> {
    /// Of `all`, in their order.
    pub(crate) fn of(all: impl IntoIterator<Item = String>) -> Listed<MOST> {
        let mut rest = all.into_iter();
        let shown = rest.by_ref().take(MOST).collect();
        Listed {
            shown,
            more: rest.count(),
        }
    }
}

impl<const MOST: usize> fmt::Display for Listed<MOST> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown.join(", "))?;
        match self.more {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}
