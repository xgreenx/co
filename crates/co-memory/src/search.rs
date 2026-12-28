//! The search of passages in this process: bge-small-en-v1.5 vectors on the Apple GPU and BM25 over the store's
//! passages, the two rankings fused by reciprocal rank. Each half is as deep as the fused list.

mod bm25;
mod encoder;
mod vectors;

use std::path::{
    Path,
    PathBuf,
};

use co_core::Home;
use indexmap::IndexMap;

pub use bm25::{
    Bm25,
    Terms,
};
pub use encoder::{
    Backend,
    Encoder,
};

use self::vectors::Vectors;
use crate::rank::{
    Ranked,
    Scored,
    SearchError,
};

/// The fusion's constant: a passage at rank r of a ranking adds 1 / (60 + r).
const FUSION: f64 = 60.0;
/// The least depth of each half, however short the answer.
const LEAST: usize = 100;
/// The model whose vectors the folder keeps: bge-small-en-v1.5 at the revision in the name's end.
const MODEL: &str = "bge-small-en-v1.5-5c38ec7c";
/// The model's tokenizer in its folder.
const TOKENIZER: &str = "tokenizer.json";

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
    /// The model's folder: `config.json`, `tokenizer.json`, `model.safetensors`.
    pub model: PathBuf,
    /// The store's folder, where the passages' vectors are kept.
    pub folder: PathBuf,
}

impl SearchFiles {
    /// The command that brings the model's files where [`SearchFiles::of`] finds them.
    pub const FETCH: &str = "curl -fL --create-dirs --remote-name-all --output-dir \
                             ~/.cache/co/memory/models/bge-small-en-v1.5-5c38ec7c \
                             'https://huggingface.co/BAAI/bge-small-en-v1.5/resolve/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/{config.json,tokenizer.json,model.safetensors}'";

    /// Whether each file of the model is there.
    pub fn stands(&self) -> bool {
        ["config.json", TOKENIZER, "model.safetensors"]
            .iter()
            .all(|file| self.model.join(file).is_file())
    }

    /// The model under `home`'s `.cache/co/memory/models/`, and the vectors in the store's
    /// folder.
    pub fn of(home: &Home, store: &Path) -> SearchFiles {
        SearchFiles {
            model: home.cache("co/memory/models").join(MODEL),
            folder: store.to_owned(),
        }
    }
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
        let encoder = Encoder::load(&files.model, backend)?;
        let path = files.folder.join(format!("{MODEL}-{backend}.vectors"));
        let mut vectors = Vectors::read(path, encoder.width())?;
        let missing = passages
            .iter()
            .map(|passage| passage.text.as_str())
            .filter(|text| vectors.get(text).is_none())
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            let found = encoder.encode(&missing)?;
            vectors.keep(&missing, &found)?;
        }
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
    fn dense_scored(&self, query: &[f32], depth: usize) -> Vec<usize> {
        let similarity = self
            .dense
            .chunks_exact(query.len())
            .map(|vector| vector.iter().zip(query).map(|(a, b)| a * b).sum::<f32>())
            .collect::<Vec<_>>();
        let mut order = (0..similarity.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| similarity[b].total_cmp(&similarity[a]));
        order.truncate(depth);
        order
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
                let passages =
                    Self::fused([self.dense_scored(vector, half), words], half)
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
}
