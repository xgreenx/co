//! The words of a text, and the records that share most of them.

use std::collections::{BTreeMap, BTreeSet};

use co_core::{Fold, STOPWORDS};

/// What stands between two words beside a space.
const BETWEEN: [char; 11] = ['/', '`', '"', '(', ')', '[', ']', '{', '}', '|', '…'];

/// A text's distinct words in one case, stop words left out.
pub(crate) struct Terms(BTreeSet<String>);

impl Terms {
    /// The words of `text`, without the punctuation around them and a possessive `'s`; a name such as `example.org` or
    /// `tool-box` is one word, a path one for each of its parts.
    pub(crate) fn of(text: &str) -> Terms {
        let words = text
            .split(|c: char| c.is_whitespace() || BETWEEN.contains(&c))
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .map(|word| word.strip_suffix("'s").unwrap_or(word))
            .filter(|word| !word.is_empty());
        let words = words.map(Fold::fold).filter(|word| !STOPWORDS.contains(&word.as_str()));
        Terms(words.collect())
    }

    /// How many there are.
    pub(crate) fn count(&self) -> usize {
        self.0.len()
    }

    /// Of `records`, each with its id and its own words, those that share a word with these, best first, each with how
    /// many it shares: a word few records hold counts more than one many hold, and of two that hold as much the later
    /// id stands first.
    pub(crate) fn nearest<I: Ord, R>(&self, records: impl IntoIterator<Item = (I, R, Terms)>) -> Vec<(usize, R)> {
        let records: Vec<(I, R, Terms)> = records.into_iter().collect();
        let weight: BTreeMap<&str, f64> = self
            .0
            .iter()
            .map(|word| {
                let holding = records
                    .iter()
                    .filter(|(_, _, Terms(words))| words.contains(word))
                    .count();
                (word.as_str(), (1.0 + records.len() as f64 / holding.max(1) as f64).ln())
            })
            .collect();
        let mut near: Vec<(f64, I, usize, R)> = records
            .into_iter()
            .filter_map(|(id, record, Terms(words))| {
                let held: Vec<&String> = self.0.intersection(&words).collect();
                let score = held.iter().map(|word| weight[word.as_str()]).sum();
                (!held.is_empty()).then_some((score, id, held.len(), record))
            })
            .collect();
        near.sort_by(|(a, one, ..), (b, other, ..)| b.total_cmp(a).then_with(|| other.cmp(one)));
        near.into_iter().map(|(_, _, held, record)| (held, record)).collect()
    }
}
