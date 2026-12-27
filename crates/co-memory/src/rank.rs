//! A search of passages: texts in, each one's passages ranked with their scores out.

use std::{
    io,
    path::{
        Path,
        PathBuf,
    },
};

/// A passage a search found, with its score.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scored {
    /// The passage's number.
    pub number: usize,
    /// Its score, higher first.
    pub score: f32,
}

/// Passages, best first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranked(pub Vec<Scored>);

/// A search that failed.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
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
    pub(crate) fn line(
        path: &Path,
        number: usize,
        source: serde_json::Error,
    ) -> SearchError {
        SearchError::Line {
            path: path.to_owned(),
            number,
            source,
        }
    }
}
