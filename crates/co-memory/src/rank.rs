//! A search of the facts: texts in, each one's facts ranked with their scores out.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fact::FactId;

/// A fact a search found, with its score.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    /// The fact.
    pub fact: FactId,
    /// Its score, higher first.
    pub score: f32,
}

/// Facts, best first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ranked(pub Vec<Scored>);

/// The facts' search a candidate selector loads once per search process.
pub trait Searcher {
    /// Each text's best `depth` facts by dense nearness and BM25 together, in the texts' order, run as one batch. Each
    /// half ranks 3 × `depth` passages (100 at least), entities among them, before the fusion: searchserve.py's
    /// `hybrid.a` with deep.py's "wide".
    fn search(&self, texts: &[String], depth: usize) -> Result<Vec<Ranked>, SearchError>;
}

/// A search that failed.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// The embedding model failed.
    #[error("embedding model: {0}")]
    Model(String),
    /// Reading the index failed.
    #[error("search index: {0}")]
    Io(#[from] io::Error),
    /// A file of the search did not read or write.
    #[error("{}: {source}", path.display())]
    File {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A line of a JSON or JSONL file does not parse.
    #[error("{} line {number}: {source}", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number, from 1.
        number: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// A situations line names no fact of the export, or has no situations or events.
    #[error("{} line {number}: {fact} is no fact of the graph, or has no situations or events", path.display())]
    Applies {
        /// The situations file.
        path: PathBuf,
        /// The line's number, from 1.
        number: usize,
        /// The fact it names.
        fact: FactId,
    },
    /// The kept vectors' file is no whole number of records.
    #[error("{}: not whole records of a 32-byte digest and {width} f32", path.display())]
    Vectors {
        /// The file.
        path: PathBuf,
        /// Each vector's length.
        width: usize,
    },
    /// A passage's vector was encoded but not kept.
    #[error("a passage's vector was encoded but not kept")]
    Unkept,
    /// The model did not load or run on its device.
    #[error("bge-small: {0}")]
    Candle(#[from] candle_core::Error),
    /// The word pieces did not load or split.
    #[error("bge-small's tokenizer: {0}")]
    Tokenizer(String),
}

impl From<tokenizers::Error> for SearchError {
    fn from(error: tokenizers::Error) -> SearchError {
        SearchError::Tokenizer(error.to_string())
    }
}

impl SearchError {
    /// The file at `path` did not read or write.
    pub(crate) fn file(path: &Path, source: io::Error) -> SearchError {
        SearchError::File {
            path: path.to_owned(),
            source,
        }
    }

    /// Line `number` of `path` does not parse.
    pub(crate) fn line(path: &Path, number: usize, source: serde_json::Error) -> SearchError {
        SearchError::Line {
            path: path.to_owned(),
            number,
            source,
        }
    }
}
