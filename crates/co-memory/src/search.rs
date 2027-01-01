//! The search of passages in this process: a model's vectors on the Apple GPU and BM25 over the store's
//! passages, the two rankings fused by reciprocal rank. Each half is as deep as the fused list.

mod bm25;
mod encoder;
mod vectors;

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use candle_transformers::models::bert::Config;
use co_core::Home;
use indexmap::IndexMap;
use serde::Deserialize;

pub use bm25::{
    Bm25,
    Terms,
};
pub use encoder::{
    Backend,
    Encoder,
};

use self::vectors::Vectors;
use crate::{
    model::{
        CONFIG,
        FILES,
        FOLDER,
        Model,
        Pooling,
    },
    rank::{
        Ranked,
        Scored,
        SearchError,
    },
};

/// The fusion's constant: a passage at rank r of a ranking adds 1 / (60 + r).
const FUSION: f64 = 60.0;
/// The least depth of each half, however short the answer.
const LEAST: usize = 100;
/// How many passages without a vector a program beside the one that keeps them encodes.
const BESIDE: usize = 64;
/// How many vectors are made between two writes of their file.
const PART: usize = 256;
/// The one kind of model that the encoder runs.
const BERT: &str = "bert";

/// A text a search embeds and ranks, by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// Its number.
    pub number: usize,
    /// The text.
    pub text: String,
}

/// The folders a search reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFiles {
    model: Model,
    /// The model's folder.
    at: PathBuf,
    /// The store's folder, where the passages' vectors are kept.
    folder: PathBuf,
}

impl SearchFiles {
    /// `model` where `home` has it, and the vectors in the folder `store`.
    pub fn of(model: Model, home: &Home, store: &Path) -> SearchFiles {
        SearchFiles {
            at: home.cache(FOLDER).join(model.to_string()),
            model,
            folder: store.to_owned(),
        }
    }

    /// Whether each file of the model is there.
    pub fn stands(&self) -> bool {
        FILES.iter().all(|file| self.at.join(file).is_file())
    }

    /// Refuses a model that the search cannot run.
    pub fn check(&self) -> Result<(), SearchError> {
        self.config().map(|_| ())
    }

    /// What the model says of itself; one that is not of the kind `bert` is refused, since its vectors would be wrong
    /// without a word.
    pub(crate) fn config(&self) -> Result<Config, SearchError> {
        let path = self.at.join(CONFIG);
        let text = fs::read_to_string(&path)
            .map_err(|source| SearchError::file(&path, source))?;
        // The kind first: another one lacks what is read of this one.
        let Kind { model_type } = serde_json::from_str(&text)
            .map_err(|source| SearchError::line(&path, 1, source))?;
        if model_type != BERT {
            return Err(SearchError::Kind { path, model_type });
        }
        serde_json::from_str(&text).map_err(|source| SearchError::line(&path, 1, source))
    }

    /// The file that keeps the vectors made on `backend`: another model, or another pooling of the same one, has its own.
    pub fn vectors(&self, backend: Backend) -> PathBuf {
        let pooled = match self.model.pooling {
            Pooling::First => "",
            Pooling::Mean => "-mean",
        };
        self.folder
            .join(format!("{}{pooled}-{backend}.vectors", self.model))
    }
}

/// What a model's `config.json` calls its kind.
#[derive(Deserialize)]
struct Kind {
    #[serde(default)]
    model_type: String,
}

/// The passages, their vectors and their BM25 index.
pub struct Search {
    encoder: Encoder,
    keys: Vec<usize>,
    /// Each passage's unit vector, laid end to end in the keys' order.
    dense: Vec<f32>,
    words: Bm25,
}

impl Search {
    /// The search of `passages`, whose order breaks ties, on `backend`. A passage without a kept vector is encoded
    /// and kept, so one passage more encodes that one alone.
    pub fn open(
        passages: &[Passage],
        files: &SearchFiles,
        backend: Backend,
    ) -> Result<Search, SearchError> {
        let encoder = Encoder::load(files, backend)?;
        let mut vectors = Vectors::read(files.vectors(backend), encoder.width())?;
        let missing = vectors.missing(passages.iter().map(|one| one.text.as_str()));
        if !missing.is_empty() {
            vectors.add(&missing, &encoder.encode(&missing)?);
            vectors.write()?;
        }
        Search::of(passages, encoder, &vectors)
    }

    /// The same for a program beside the one that keeps the vectors, by [`Search::keep`]: it writes none. It encodes the first
    /// [`BESIDE`] that are missing for itself and leaves out the passages of the others, so that a new store takes it no minutes.
    pub fn beside(
        passages: &[Passage],
        files: &SearchFiles,
        backend: Backend,
    ) -> Result<Search, SearchError> {
        let encoder = Encoder::load(files, backend)?;
        let mut vectors = Vectors::read(files.vectors(backend), encoder.width())?;
        let missing = vectors.missing(passages.iter().map(|one| one.text.as_str()));
        let (first, left) = missing.split_at(missing.len().min(BESIDE));
        if !first.is_empty() {
            vectors.add(first, &encoder.encode(first)?);
        }
        if !left.is_empty() {
            tracing::warn!(
                left = left.len(),
                "co memory: passages without a vector yet are not searched"
            );
        }
        let there = passages.iter();
        let there = there.filter(|one| vectors.get(&one.text).is_some());
        let there: Vec<Passage> = there.cloned().collect();
        Search::of(&there, encoder, &vectors)
    }

    /// Makes the vectors that `passages` lack in the folder of `files`, a part at a time so that a stop loses little, and throws away
    /// those of no passage: the folder is this search's alone.
    pub fn keep(
        passages: &[String],
        files: &SearchFiles,
        backend: Backend,
    ) -> Result<(), SearchError> {
        let encoder = Encoder::load(files, backend)?;
        let mut vectors = Vectors::read(files.vectors(backend), encoder.width())?;
        for part in vectors
            .missing(passages.iter().map(String::as_str))
            .chunks(PART)
        {
            vectors.add(part, &encoder.encode(part)?);
            vectors.write()?;
        }
        vectors.forget_all_but(passages.iter().map(String::as_str))
    }

    fn of(
        passages: &[Passage],
        encoder: Encoder,
        vectors: &Vectors,
    ) -> Result<Search, SearchError> {
        let mut dense = Vec::with_capacity(passages.len() * encoder.width());
        for passage in passages {
            dense.extend_from_slice(
                vectors.get(&passage.text).ok_or(SearchError::Unkept)?,
            );
        }
        Ok(Search {
            words: Bm25::of(passages.iter().map(|passage| passage.text.as_str())),
            keys: passages.iter().map(|passage| passage.number).collect(),
            dense,
            encoder,
        })
    }

    /// The passages by cosine to `query`, best first, at most `depth`; a tie goes to the earlier passage.
    fn dense_scored(&self, query: &[f32], depth: usize) -> Vec<(usize, f32)> {
        let similarity = self
            .dense
            .chunks_exact(query.len())
            .map(|vector| vector.iter().zip(query).map(|(a, b)| a * b).sum::<f32>())
            .collect::<Vec<_>>();
        let mut order = (0..similarity.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| similarity[b].total_cmp(&similarity[a]));
        order.truncate(depth);
        order
            .into_iter()
            .map(|place| (place, similarity[place]))
            .collect()
    }

    /// Reciprocal rank fusion of the passages' places, best first, at most `depth`; a tie goes to the place met first,
    /// the rankings in order.
    fn fused(rankings: [Vec<usize>; 2], depth: usize) -> Vec<(usize, f64)> {
        let mut score = IndexMap::<usize, f64>::new();
        for ranking in rankings {
            for (rank, place) in ranking.into_iter().enumerate() {
                *score.entry(place).or_insert(0.0) += 1.0 / (FUSION + rank as f64 + 1.0);
            }
        }
        let mut fused = score.into_iter().collect::<Vec<_>>();
        fused.sort_by(|a, b| b.1.total_cmp(&a.1));
        fused.truncate(depth);
        fused
    }
}

impl Search {
    /// Each text's best `depth` passages by dense nearness and BM25 together, in the texts' order, run as one batch. Each
    /// half ranks 3 × `depth` passages (100 at least) before the fusion.
    pub fn search(
        &self,
        texts: &[String],
        depth: usize,
    ) -> Result<Vec<Ranked>, SearchError> {
        let queries = texts.iter().map(String::as_str).collect::<Vec<_>>();
        let found = self.encoder.encode(&queries)?;
        let half = LEAST.max(3 * depth);
        Ok(texts
            .iter()
            .zip(found.chunks_exact(self.encoder.width()))
            .map(|(text, vector)| {
                let words = self
                    .words
                    .scored(text, half)
                    .into_iter()
                    .map(|(place, _)| place)
                    .collect();
                let dense = self.dense_scored(vector, half);
                let dense = dense.into_iter().map(|(place, _)| place).collect();
                let passages = Self::fused([dense, words], half)
                    .into_iter()
                    .map(|(place, score)| Scored {
                        number: self.keys[place],
                        score: score as f32,
                    })
                    .take(depth)
                    .collect();
                Ranked(passages)
            })
            .collect())
    }

    /// Every passage by its cosine to `text` alone, best first: for passages that say a thing in other words than `text` does.
    pub fn nearest(&self, text: &str) -> Result<Ranked, SearchError> {
        let vector = self.encoder.encode(&[text])?;
        let near = self.dense_scored(&vector, self.keys.len()).into_iter();
        Ok(Ranked(
            near.map(|(place, score)| Scored {
                number: self.keys[place],
                score,
            })
            .collect(),
        ))
    }
}
