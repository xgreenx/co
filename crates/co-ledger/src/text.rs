//! Quotes, compared whatever their case and spacing.

use co_core::Fold as _;

/// A text by its words, whatever whitespace stands between them.
pub(crate) trait Words {
    /// Its words joined by one space and case-folded: the form two quotes compare in.
    fn folded(&self) -> String;
}

impl Words for str {
    /// Built in one pass: a search folds every record there is.
    fn folded(&self) -> String {
        let mut folded = String::with_capacity(self.len());
        for word in self.split_whitespace() {
            if !folded.is_empty() {
                folded.push(' ');
            }
            match word.is_ascii() {
                true => folded.extend(word.chars().map(|c| c.to_ascii_lowercase())),
                false => folded.push_str(&word.fold()),
            }
        }
        folded
    }
}
