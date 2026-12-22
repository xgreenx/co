//! Quotes, compared whatever their case and spacing.

use co_core::Fold;

/// A text by its words, whatever whitespace stands between them.
pub(crate) trait Words {
    /// Its words joined by one space.
    fn one_line(&self) -> String;

    /// Its words joined by one space and case-folded: the form two quotes compare in.
    fn folded(&self) -> String;
}

impl Words for str {
    fn one_line(&self) -> String {
        self.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn folded(&self) -> String {
        self.one_line().fold()
    }
}
