//! Texts held against each other by their words: which of them ask for much the same.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::LazyLock,
};

use co_core::{
    Fold,
    pattern,
};
use regex::Regex;

use crate::terms::Terms;

/// A sentence that so many of the texts hold says nothing of any of them, as one that a whole list was given.
const COMMON: usize = 3;
/// The least part of a text's own weight that a near one's shared words have.
const SHARE: f64 = 0.24;
/// The fewest words that near texts share.
const WORDS: usize = 8;
/// A number, which may be all that differs in a sentence of a list.
static NUMBER: LazyLock<Regex> = pattern!(r"\d+");

/// Texts, each by the words of the sentences that are its own.
pub struct Likeness(Vec<Terms>);

impl Likeness {
    /// Of `texts`, each given as its sentences.
    pub fn of(texts: &[Vec<String>]) -> Likeness {
        let key =
            |sentence: &String| NUMBER.replace_all(&sentence.fold(), "#").into_owned();
        let mut holding: BTreeMap<String, usize> = BTreeMap::new();
        for text in texts {
            for sentence in text.iter().map(key).collect::<BTreeSet<_>>() {
                *holding.entry(sentence).or_default() += 1;
            }
        }
        let own = |text: &Vec<String>| {
            let own = text
                .iter()
                .filter(|sentence| holding[&key(sentence)] < COMMON);
            Terms::of(&own.map(String::as_str).collect::<Vec<_>>().join(" "))
        };
        Likeness(texts.iter().map(own).collect())
    }

    /// The places of the other texts that the one at `place` is near to, the nearest first.
    pub fn near(&self, place: usize) -> Vec<usize> {
        let texts = self.0.iter().enumerate();
        let weighed = self.0[place].weighed(texts.map(|(at, words)| (at, at, words)));
        let own = weighed.iter().find(|near| near.record == place);
        let least = own.map_or(f64::INFINITY, |own| SHARE * own.weight);
        weighed
            .iter()
            .filter(|near| near.record != place)
            .filter(|near| near.weight >= least && near.held >= WORDS)
            .map(|near| near.record)
            .collect()
    }
}
