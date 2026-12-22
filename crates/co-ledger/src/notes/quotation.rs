//! Words a note quotes, looked for in the text of their place.

use crate::text::Words;

/// Stands in a quotation for words left out.
const GAP: char = '…';

/// The words a member copied from a place. Case does not count, any space is any other, and `…` stands for words left
/// out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quotation(Vec<String>);

impl Quotation {
    /// The quotation `text` writes.
    pub fn of(text: &str) -> Quotation {
        Quotation(
            text.split(GAP)
                .map(Words::folded)
                .filter(|piece| !piece.is_empty())
                .collect(),
        )
    }

    /// Whether its pieces stand in `text`, each after the one before it. One without a word stands nowhere.
    pub fn stands_in(&self, text: &str) -> bool {
        let text = text.folded();
        let after_all = self
            .0
            .iter()
            .try_fold(text.as_str(), |rest, piece| Some(rest.split_once(piece.as_str())?.1));
        !self.0.is_empty() && after_all.is_some()
    }
}
