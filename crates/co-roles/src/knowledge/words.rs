//! The content words of a text, and how close two texts are by them.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use co_core::STOPWORDS;
use regex::Regex;

/// At or above this share of shared words two statements say the same thing.
const DUPLICATE_JACCARD: f64 = 0.7;
/// The share of the shorter statement's words the longer must hold to say the same thing.
const DUPLICATE_OVERLAP: f64 = 0.9;
/// The share of a record's words a sentence of another layer must hold for the record to restate it.
const RESTATES_OVERLAP: f64 = 0.8;
/// At or above this share of shared words two statements share their subject.
const RELATED_JACCARD: f64 = 0.45;
/// The fewest content words an overlap or restatement counts on, and a sentence needs.
pub(crate) const OVERLAP_MIN_WORDS: usize = 6;

const NEGATIONS: [&str; 8] = ["not", "no", "never", "none", "nothing", "without", "cannot", "nor"];
/// Each suffix a stem drops, with what replaces it; the first that fits applies.
const SUFFIXES: [(&str, &str); 5] = [("ies", "y"), ("ing", ""), ("ed", ""), ("es", ""), ("s", "")];

static NOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"n't\b").expect("a valid pattern"));
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z0-9_]+").expect("a valid pattern"));

/// The content words of a text, lowercased and lightly stemmed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words(BTreeSet<String>);

impl Words {
    /// The words of `text`: `n't` read as `not`, stopwords dropped.
    pub fn of(text: &str) -> Words {
        let lower = NOT.replace_all(&text.to_lowercase(), " not").into_owned();
        Words(
            WORD.find_iter(&lower)
                .map(|m| m.as_str())
                .filter(|w| !STOPWORDS.contains(w))
                .map(stem)
                .collect(),
        )
    }

    /// The words without their negations.
    pub fn content(&self) -> Words {
        Words(
            self.0
                .iter()
                .filter(|w| !NEGATIONS.contains(&w.as_str()))
                .cloned()
                .collect(),
        )
    }

    /// Whether the text says no, never or not.
    pub fn negated(&self) -> bool {
        self.0.iter().any(|w| NEGATIONS.contains(&w.as_str()))
    }

    /// Shared words over all words of both; 0 when both are empty.
    pub fn jaccard(&self, other: &Words) -> f64 {
        let union = self.0.union(&other.0).count();
        if union == 0 {
            return 0.0;
        }
        self.shared(other) as f64 / union as f64
    }

    /// Whether two records say the same thing, negation aside.
    pub fn same(&self, other: &Words) -> bool {
        let (a, b) = (self.content(), other.content());
        if a.jaccard(&b) >= DUPLICATE_JACCARD {
            return true;
        }
        a.len().min(b.len()) >= OVERLAP_MIN_WORDS && a.overlap(&b) >= DUPLICATE_OVERLAP
    }

    /// Whether a record says little beyond a sentence from another layer.
    pub fn restates(&self, sentence: &Words) -> bool {
        let (a, b) = (self.content(), sentence.content());
        self.negated() == sentence.negated()
            && a.len() >= OVERLAP_MIN_WORDS
            && a.shared(&b) as f64 / a.len() as f64 >= RESTATES_OVERLAP
    }

    /// Whether two statements share most of their subject.
    pub fn related(&self, other: &Words) -> bool {
        self.content().jaccard(&other.content()) >= RELATED_JACCARD
    }

    /// How many words there are.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    fn shared(&self, other: &Words) -> usize {
        self.0.intersection(&other.0).count()
    }

    /// Shared words over the smaller set's; 0 when either is empty.
    fn overlap(&self, other: &Words) -> f64 {
        let smaller = self.len().min(other.len());
        if smaller == 0 {
            return 0.0;
        }
        self.shared(other) as f64 / smaller as f64
    }
}

/// `word` without its plural, tense or `-ing` ending, then a final `e`; `word` is ASCII, as `WORD` finds it.
fn stem(word: &str) -> String {
    let mut stem = word.to_owned();
    if let Some((suffix, replacement)) = SUFFIXES
        .iter()
        .find(|(suffix, _)| stem.len() > suffix.len() + 3 && stem.ends_with(suffix))
    {
        stem.truncate(stem.len() - suffix.len());
        stem.push_str(replacement);
    }
    if stem.len() > 4 && stem.ends_with('e') {
        stem.pop();
    }
    stem
}
