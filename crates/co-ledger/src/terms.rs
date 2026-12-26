//! The words of a text, and the records that share most of them.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    Fold,
    Okapi,
    STOPWORDS,
};

/// What stands between two words beside a space.
const BETWEEN: [char; 11] = ['/', '`', '"', '(', ')', '[', ']', '{', '}', '|', '…'];

/// A text's distinct words in one case, stop words left out.
pub struct Terms(BTreeSet<String>);

impl Terms {
    /// The words of `text`, without the punctuation around them and a possessive `'s`; a name such as `example.org` or
    /// `tool-box` is one word, a path one for each of its parts.
    pub fn of(text: &str) -> Terms {
        let words = text
            .split(|c: char| c.is_whitespace() || BETWEEN.contains(&c))
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .map(|word| word.strip_suffix("'s").unwrap_or(word))
            .filter(|word| !word.is_empty());
        let words = words
            .map(Fold::fold)
            .filter(|word| !STOPWORDS.contains(&word.as_str()));
        Terms(words.collect())
    }

    /// How many there are.
    pub(crate) fn count(&self) -> usize {
        self.0.len()
    }

    /// Whether these and `other` share more than half the words of the shorter one.
    pub fn mostly(&self, other: &Terms) -> bool {
        let shared = self.0.intersection(&other.0).count();
        2 * shared > self.count().min(other.count())
    }

    /// Of `records`, each with its id and its own words, those that share a word with these, best first, each with how
    /// many it shares: a word few records hold counts more than one many hold, a word in a short record more than in a
    /// long one, and of two that weigh as much the later id stands first.
    pub(crate) fn nearest<I: Ord, R>(
        &self,
        records: impl IntoIterator<Item = (I, R, Terms)>,
    ) -> Vec<(usize, R)> {
        let records: Vec<(I, R, Terms)> = records.into_iter().collect();
        let texts = Okapi::of(records.iter().map(|(_, _, words)| words.count()));
        let holding: BTreeMap<&str, usize> = self
            .0
            .iter()
            .map(|word| {
                let holding = records
                    .iter()
                    .filter(|(_, _, Terms(words))| words.contains(word));
                (word.as_str(), holding.count())
            })
            .collect();
        let mut near: Vec<(f64, I, usize, R)> = records
            .into_iter()
            .filter_map(|(id, record, words)| {
                let held: Vec<&String> = self.0.intersection(&words.0).collect();
                let weigh = |word: &&String| {
                    texts.weight(holding[word.as_str()], 1, words.count())
                };
                let weight = held.iter().map(weigh).sum();
                (!held.is_empty()).then_some((weight, id, held.len(), record))
            })
            .collect();
        near.sort_by(|(a, one, ..), (b, other, ..)| {
            b.total_cmp(a).then_with(|| other.cmp(one))
        });
        near.into_iter()
            .map(|(_, _, held, record)| (held, record))
            .collect()
    }
}
