//! What the worker was started with, such as the card of its role: the passages of it that are nearest to some texts.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_session::transcript::Transcript;

use super::{
    WorkState,
    words_of,
};

/// The most passages for one text: a text may say in one place what the start says in several.
const PASSAGES: usize = 6;
/// The fewest words of a passage: a shorter line is a heading or a part of a table's frame.
const FEWEST: usize = 4;

/// The lines of a start.
pub(crate) struct Started {
    /// Each line with its words.
    lines: Vec<(String, BTreeSet<String>)>,
    /// In how many of them each word stands.
    held: BTreeMap<String, usize>,
}

impl WorkState {
    /// What its worker was started with. A transcript that does not read tells of nothing.
    pub(crate) fn started(&self) -> Started {
        let transcript = self.transcript.clone().map(Transcript::at);
        let texts = transcript.map(|transcript| transcript.started_with(self.length));
        let texts = texts.transpose().unwrap_or_else(|error| {
            tracing::warn!(%error, "co memory: what the worker was started with does not read");
            None
        });
        Started::of(&texts.unwrap_or_default())
    }
}

impl Started {
    fn words(text: &str) -> BTreeSet<String> {
        words_of(text).into_iter().map(|(word, ..)| word).collect()
    }

    fn of(texts: &[String]) -> Started {
        let lines = texts.iter().flat_map(|text| text.lines()).map(str::trim);
        let lines = lines
            .filter(|line| line.split_whitespace().count() >= FEWEST)
            .map(|line| (line.to_owned(), Started::words(line)));
        let lines: Vec<_> = lines.collect();
        let mut held = BTreeMap::new();
        for word in lines.iter().flat_map(|(_, words)| words) {
            *held.entry(word.clone()).or_default() += 1;
        }
        Started { lines, held }
    }

    /// How much a passage that shares `words` says of a text: a word that stands in few lines says more.
    fn weight<'w>(&self, words: impl Iterator<Item = &'w String>) -> f64 {
        let all = self.lines.len() as f64;
        words
            .filter_map(|word| self.held.get(word))
            .map(|held| (all / *held as f64).ln())
            .sum()
    }

    /// The places of the lines nearest to `text`, the nearest first: each next one shares the most of the words that those before it
    /// lack.
    fn near(&self, text: &str) -> Vec<usize> {
        let mut left = Started::words(text);
        let mut near = Vec::new();
        while near.len() < PASSAGES {
            let weighed = self.lines.iter().enumerate();
            let weighed = weighed.map(|(place, (_, words))| {
                (place, self.weight(words.intersection(&left)))
            });
            let Some((place, weight)) = weighed.max_by(|(_, a), (_, b)| a.total_cmp(b))
            else {
                break;
            };
            if weight <= 0.0 {
                break;
            }
            near.push(place);
            left.retain(|word| !self.lines[place].1.contains(word));
        }
        near
    }

    /// The lines that are nearest to any of `texts`, each once and in the order of the start.
    pub(crate) fn passages<'t>(&self, texts: impl Iterator<Item = &'t str>) -> Vec<&str> {
        let places: BTreeSet<usize> = texts.flat_map(|text| self.near(text)).collect();
        let lines = places.into_iter().filter_map(|place| self.lines.get(place));
        lines.map(|(line, _)| line.as_str()).collect()
    }
}
