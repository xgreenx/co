//! What a text holds of a question: its terms as phrases and its words, less their endings, each word weighed by how
//! few records of its shelf hold it and how long the record is.

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::HashMap,
    sync::LazyLock,
};

use co_core::{
    Okapi,
    STOPWORDS,
};

use crate::text::Words;

/// The stop words by their first byte, looked up once for each word of every record: a few compares cost less than a
/// hash.
static STOPS: LazyLock<Vec<Vec<&str>>> = LazyLock::new(|| {
    let mut stops = vec![Vec::new(); 256];
    for word in STOPWORDS {
        stops[first(word)].push(*word);
    }
    stops
});

/// The straight and the curled apostrophe.
const APOSTROPHES: [char; 2] = ['\'', '’'];

/// A question's terms, each as a phrase, and their distinct words.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    /// Each term, folded.
    phrases: Vec<String>,
    /// Each distinct word of the terms, to its place in [`Looked::counts`].
    words: HashMap<String, usize>,
    /// Whether one of them begins with this byte, as [`stem`] leaves the first of each word: most words of a record are
    /// passed over by it.
    begins: Vec<bool>,
}

/// How much of a search a text holds: the terms it holds as phrases, then the distinct words of all terms it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Matched {
    pub phrases: usize,
    pub words: usize,
}

/// What a search finds in a record's text.
pub(crate) struct Looked {
    phrases: usize,
    /// How often it holds each word of the search.
    counts: Vec<usize>,
    /// How many words it has.
    length: usize,
}

/// How well a record answers a search. The more phrases rank first, so an exact phrase beats a record that only shares
/// its words; then the words it holds, each by how few records hold it and how long this one is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Answer {
    pub matched: Matched,
    weight: f64,
}

/// The records weighed against each other: how long they are, and how many hold each word of the search.
pub(crate) struct Shelf {
    texts: Okapi,
    holding: Vec<usize>,
}

impl Asked {
    /// The search for `terms`, by the words too of those that `worded` holds for.
    pub(crate) fn of(terms: &[&str], worded: impl Fn(&str) -> bool) -> Asked {
        let mut words = HashMap::new();
        for term in terms.iter().filter(|term| worded(term)) {
            let term = term.folded();
            for word in told(&term) {
                let place = words.len();
                words.entry(stem(word).into_owned()).or_insert(place);
            }
        }
        let mut begins = vec![false; 256];
        for word in words.keys() {
            begins[first(word)] = true;
        }
        Asked {
            phrases: terms.iter().map(|term| term.folded()).collect(),
            words,
            begins,
        }
    }

    /// Every term and every word: the most a record can hold.
    pub(crate) fn whole(&self) -> Matched {
        Matched {
            phrases: self.phrases.len(),
            words: self.words.len(),
        }
    }

    /// What `text` holds of the search.
    pub(crate) fn look(&self, text: &str) -> Looked {
        let text = text.folded();
        let mut looked = Looked {
            phrases: self
                .phrases
                .iter()
                .filter(|phrase| text.contains(phrase.as_str()))
                .count(),
            counts: vec![0; self.words.len()],
            length: 0,
        };
        for word in told(&text) {
            looked.length += 1;
            if self.begins[first(word)]
                && let Some(&place) = self.words.get(stem(word).as_ref())
            {
                looked.counts[place] += 1;
            }
        }
        looked
    }
}

/// The words of the folded `text` that tell it from another: letters and digits without a possessive `'s`, less the stop
/// words.
fn told(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && !APOSTROPHES.contains(&c))
        .map(|word| {
            APOSTROPHES
                .iter()
                .find_map(|&mark| word.strip_suffix('s')?.strip_suffix(mark))
                .unwrap_or(word)
        })
        .flat_map(|word| word.split(APOSTROPHES))
        .filter(|word| !word.is_empty() && !STOPS[first(word)].contains(word))
}

/// The first byte of `word`, as a place among all bytes; 0 for no word.
fn first(word: &str) -> usize {
    word.bytes().next().map_or(0, usize::from)
}

/// `word` without its plural, tense or `-ing` ending, a final `e` and a letter doubled before the ending, so `running`,
/// `runs` and `run` are one word.
fn stem(word: &str) -> Cow<'_, str> {
    let without = |word: &str, ending: &str, over: usize| {
        let stem = word.strip_suffix(ending).filter(|_| word.len() > over)?;
        Some(stem.len())
    };
    if let Some(end) = without(word, "ies", 5) {
        return Cow::Owned(format!("{}y", &word[..end]));
    }
    let end = without(word, "ing", 5)
        .or_else(|| without(word, "ed", 4))
        .or_else(|| without(word, "es", 4))
        .or_else(|| without(word, "s", 3).filter(|_| !word.ends_with("ss")));
    let mut stem = &word[..end.unwrap_or(word.len())];
    if let Some(end) = without(stem, "e", 3) {
        stem = &stem[..end];
    }
    let mut letters = stem.chars();
    if let (Some(last), Some(before)) = (letters.next_back(), letters.next_back())
        && last == before
        && stem.len() > 3
        && last.is_alphabetic()
        && !['l', 's'].contains(&last)
    {
        stem = &stem[..stem.len() - last.len_utf8()];
    }
    Cow::Borrowed(stem)
}

impl Shelf {
    /// The shelf of the records `looked` at.
    pub(crate) fn of(asked: &Asked, looked: &[Looked]) -> Shelf {
        let holding = |word: usize| {
            looked
                .iter()
                .filter(|record| record.counts[word] > 0)
                .count()
        };
        Shelf {
            texts: Okapi::of(looked.iter().map(|record| record.length)),
            holding: (0..asked.words.len()).map(holding).collect(),
        }
    }

    /// How well the record `looked` at answers the search.
    pub(crate) fn answer(&self, looked: &Looked) -> Answer {
        let held = looked
            .counts
            .iter()
            .zip(&self.holding)
            .filter(|(count, _)| **count > 0);
        Answer {
            matched: Matched {
                phrases: looked.phrases,
                words: held.clone().count(),
            },
            weight: held
                .map(|(&count, &holding)| {
                    self.texts.weight(holding, count, looked.length)
                })
                .sum(),
        }
    }
}

impl Answer {
    /// Whether the record holds anything of the search.
    pub(crate) fn matches(&self) -> bool {
        self.matched != Matched::default()
    }

    /// The order by phrases, then by weight.
    pub(crate) fn total_cmp(&self, other: &Answer) -> Ordering {
        let phrases = self.matched.phrases.cmp(&other.matched.phrases);
        phrases.then_with(|| self.weight.total_cmp(&other.weight))
    }
}
