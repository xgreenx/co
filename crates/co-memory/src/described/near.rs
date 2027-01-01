//! The texts that are nearest to some words.

use std::{
    collections::BTreeSet,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Descriptions,
    Text,
};
use crate::{
    Backend,
    Passage,
    Ranked,
    Search,
    SearchError,
    SearchFiles,
};

/// What of a text is near to some words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    /// A situation that the model named.
    Situation,
    /// A moment that its writer named.
    Moment,
    /// Its own words.
    Words,
}

co_core::named!(By);

/// A word that is no kind of passage.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is no passage: situation, moment or words")]
pub struct NoPassage(String);

impl FromStr for By {
    type Err = NoPassage;

    fn from_str(name: &str) -> Result<By, NoPassage> {
        co_core::named(name).ok_or_else(|| NoPassage(name.to_owned()))
    }
}

/// How the passages are held against some words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    /// By their meaning alone, which finds what is said in other words.
    #[default]
    Meaning,
    /// By the words that they share too, which finds a command, a path or an id.
    WordsToo,
}

/// A text that may fit, and its passage that is nearest to the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The text.
    pub text: Text,
    /// What the passage is.
    pub by: By,
    /// The passage.
    pub passage: String,
    /// The cosine of the two, or by [`Measure::WordsToo`] the sum of its places in both rankings.
    pub score: f32,
}

/// The texts that stand, each found by its own words, by the moments its writer named and by its situations once it is described: a
/// text is found from the moment it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passages {
    texts: Vec<Text>,
    each: Vec<(usize, By, String)>,
}

impl Passages {
    /// Those of `texts`, as `described` has them.
    pub fn of(texts: Vec<Text>, described: &Descriptions) -> Passages {
        let when = |text: &Text| described.of(text).map(|known| known.when.clone());
        let texts = texts.into_iter().map(|text| {
            let when = when(&text).unwrap_or_default();
            (text, when)
        });
        Passages::beside(texts)
    }

    /// Those of texts that each have their situations beside them.
    pub fn beside(texts: impl IntoIterator<Item = (Text, Vec<String>)>) -> Passages {
        let (texts, situations): (Vec<Text>, Vec<Vec<String>>) =
            texts.into_iter().unzip();
        let mut each = Vec::new();
        for (place, (text, when)) in texts.iter().zip(&situations).enumerate() {
            each.extend(when.iter().map(|said| (place, By::Situation, said.clone())));
            let moments = text.moments.iter();
            each.extend(moments.map(|said| (place, By::Moment, said.clone())));
            each.push((place, By::Words, text.words.clone()));
        }
        Passages { texts, each }
    }

    /// Those of the kinds `by` alone. A text that has none of them is not found.
    pub fn only(mut self, by: &[By]) -> Passages {
        self.each.retain(|(_, is, _)| by.contains(is));
        self
    }

    /// The `most` texts that `may_read` lets through, each once by its first passage in `ranked`, whose numbers are the passages'
    /// places. One that it keeps back takes no place.
    pub fn best(
        &self,
        ranked: &Ranked,
        most: usize,
        may_read: impl Fn(&Text) -> bool,
    ) -> Vec<Candidate> {
        let mut seen = BTreeSet::new();
        let near = ranked.0.iter().filter_map(|scored| {
            let (place, by, passage) = self.each.get(scored.number)?;
            let text = self.texts.get(*place)?;
            (seen.insert(*place) && may_read(text)).then(|| Candidate {
                text: text.clone(),
                by: *by,
                passage: passage.clone(),
                score: scored.score,
            })
        });
        near.take(most).collect()
    }

    /// Each passage with its place.
    pub fn numbered(&self) -> Vec<Passage> {
        let each = self.each.iter().enumerate();
        each.map(|(number, (_, _, said))| Passage {
            number,
            text: said.clone(),
        })
        .collect()
    }
}

/// The model over the passages.
pub struct Near {
    search: Search,
    over: Passages,
}

impl Near {
    /// The model over `passages` by the vectors that are kept, as [`Search::beside`] has it.
    pub fn beside(
        passages: Passages,
        files: &SearchFiles,
        backend: Backend,
    ) -> Result<Near, SearchError> {
        Ok(Near {
            search: Search::beside(&passages.numbered(), files, backend)?,
            over: passages,
        })
    }

    /// The `most` texts of those that `may_read` lets through whose best passage is nearest to `words`, the nearest first. One
    /// that it keeps back takes no place.
    pub fn to(
        &self,
        words: &str,
        most: usize,
        may_read: impl Fn(&Text) -> bool,
    ) -> Result<Vec<Candidate>, SearchError> {
        let ranked = self.search.nearest(words)?;
        Ok(self.over.best(&ranked, most, may_read))
    }

    /// The same by `measure`.
    pub fn by(
        &self,
        measure: Measure,
        words: &str,
        most: usize,
        may_read: impl Fn(&Text) -> bool,
    ) -> Result<Vec<Candidate>, SearchError> {
        if measure == Measure::Meaning {
            return self.to(words, most, may_read);
        }
        let ranked = self
            .search
            .search(&[words.to_owned()], self.over.each.len())?;
        let ranked = ranked.first().cloned().unwrap_or_default();
        Ok(self.over.best(&ranked, most, may_read))
    }
}
