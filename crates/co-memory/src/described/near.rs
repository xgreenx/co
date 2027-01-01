//! The texts that are nearest to some words.

use std::collections::BTreeSet;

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

/// A text that may fit, and its passage that is nearest to the words.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The text.
    pub text: Text,
    /// What the passage is.
    pub by: By,
    /// The passage.
    pub passage: String,
    /// The cosine of the two.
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
        let mut each = Vec::new();
        for (place, text) in texts.iter().enumerate() {
            let when = described.of(text).map(|known| known.when.as_slice());
            let when = when.unwrap_or_default().iter();
            each.extend(when.map(|said| (place, By::Situation, said.clone())));
            let moments = text.moments.iter();
            each.extend(moments.map(|said| (place, By::Moment, said.clone())));
            each.push((place, By::Words, text.words.clone()));
        }
        Passages { texts, each }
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

/// The model, loaded once, over the passages as they were last.
pub struct Near {
    search: Search,
    over: Passages,
}

impl Near {
    /// The model over `passages`: `before`, where it is loaded already, encodes the new ones alone.
    pub fn over(
        before: Option<Near>,
        passages: Passages,
        files: &SearchFiles,
        backend: Backend,
    ) -> Result<Near, SearchError> {
        let numbered = passages.numbered();
        let search = match before {
            Some(near) if near.over == passages => return Ok(near),
            Some(near) => near.search.renewed(&numbered, files, backend)?,
            None => Search::open(&numbered, files, backend)?,
        };
        search.forget_all_but(&numbered, files, backend)?;
        Ok(Near {
            search,
            over: passages,
        })
    }

    /// The model over `passages` in a program beside the daemon, which alone writes the vectors: one that is not kept yet is made
    /// for this program.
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
}
