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
    search::{
        Bm25,
        Terms,
    },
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
    /// By the shared words alone: a text's passages count as one, and a text that shares none comes last.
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
    /// The cosine of the two, by [`Measure::WordsToo`] the sum of its places in both rankings, or by
    /// [`Measure::Words`] its BM25.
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

    /// The `most` texts that `may_read` lets through by [`Measure::Words`], each with its first passage. Of two that share as much
    /// the earlier one comes first.
    pub fn sharing(
        &self,
        words: &str,
        most: usize,
        may_read: impl Fn(&Text) -> bool,
    ) -> Vec<Candidate> {
        let of_one: Vec<&[(usize, By, String)]> =
            self.each.chunk_by(|(a, ..), (b, ..)| a == b).collect();
        let joined = of_one.iter().map(|passages| {
            let said: Vec<&str> =
                passages.iter().map(|(_, _, said)| said.as_str()).collect();
            Terms::parted(&said.join(" "))
        });
        let scores = Bm25::of_terms(joined).scores(Terms::parted(words));
        let mut ranked: Vec<_> = of_one.into_iter().zip(scores).collect();
        ranked.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        let sharing = ranked.into_iter().filter_map(|(passages, score)| {
            let (place, by, passage) = passages.first()?;
            let text = self.texts.get(*place)?;
            may_read(text).then(|| Candidate {
                text: text.clone(),
                by: *by,
                passage: passage.clone(),
                score: score as f32,
            })
        });
        sharing.take(most).collect()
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
        match measure {
            Measure::Meaning => self.to(words, most, may_read),
            Measure::WordsToo => {
                let ranked = self
                    .search
                    .search(&[words.to_owned()], self.over.each.len())?;
                let ranked = ranked.first().cloned().unwrap_or_default();
                Ok(self.over.best(&ranked, most, may_read))
            }
            Measure::Words => Ok(self.over.sharing(words, most, may_read)),
        }
    }
}
