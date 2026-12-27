//! A ledger log outside every task, `<folder>/events.jsonl` on the tasks branch: its lines, as co writes and reads
//! them.

use co_core::{
    Object,
    Refuses,
    json_lines,
};
use co_store::store::StoreError;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    Serializer,
    de::{
        DeserializeOwned,
        Error as _,
    },
};
use serde_json::value::RawValue;
use thiserror::Error;

/// Why a ledger log does not read: the store, or a line that reads as no row of it.
#[derive(Debug, Error)]
pub enum LogError {
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// A line that is no JSON object or no row of the log.
    #[error("{folder} line {line}: {source}")]
    Unread {
        /// The log's folder.
        folder: &'static str,
        /// The line's number, from 1.
        line: usize,
        /// Why it reads as no row.
        source: serde_json::Error,
    },
    /// A row another version of co wrote.
    #[error("{folder} row {id} is version {found}; this co reads {}", Version::ONE)]
    Version {
        /// The log's folder.
        folder: &'static str,
        /// The row's id as the line spells it.
        id: String,
        /// The version it records.
        found: String,
    },
    /// A row that adds an id the log already holds.
    #[error("{folder} row {id} is added twice")]
    Repeated {
        /// The log's folder.
        folder: &'static str,
        /// The id.
        id: String,
    },
}

impl Refuses for LogError {}

/// A row as a log's text holds it.
pub(crate) trait Rows: DeserializeOwned {
    /// The log's folder, as an error names it.
    const LOG: &'static str;

    /// Each row of the log's text, its blank lines left out. A row of another version is refused by its id before
    /// its fields are read.
    fn rows(text: &str) -> Result<Vec<Self>, LogError> {
        Self::each(text).collect()
    }

    /// Each line of the log's text that is not blank, as its row or why it is none.
    fn each(text: &str) -> impl Iterator<Item = Result<Self, LogError>> {
        json_lines(text)
            .into_iter()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
            .map(|(at, line)| Self::row(at + 1, line))
    }

    /// The row line `line` of the log holds.
    fn row(line: usize, text: &str) -> Result<Self, LogError> {
        let unread = |source| LogError::Unread {
            folder: Self::LOG,
            line,
            source,
        };
        let Object(Spelled { v, id }) = serde_json::from_str(text).map_err(unread)?;
        if v.is_some_and(|v| serde_json::from_str::<Version>(v.get()).is_ok()) {
            return serde_json::from_str(text).map_err(unread);
        }
        let spelled = |id: &RawValue| {
            serde_json::from_str(id.get()).unwrap_or_else(|_| id.get().to_owned())
        };
        Err(LogError::Version {
            folder: Self::LOG,
            id: id.map_or("without an id".to_owned(), spelled),
            found: v.map_or("none", RawValue::get).to_owned(),
        })
    }
}

/// What each version's rows hold, as the line spells it.
#[derive(Deserialize)]
struct Spelled<'a> {
    #[serde(borrow)]
    v: Option<&'a RawValue>,
    #[serde(borrow)]
    id: Option<&'a RawValue>,
}

/// The version of a ledger log's line format: this co reads and writes 1 alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Version;

impl Version {
    /// The one version this co reads and writes.
    const ONE: u32 = 1;
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(Version::ONE)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u32::deserialize(deserializer)? {
            Version::ONE => Ok(Version),
            found => Err(D::Error::custom(format!(
                "version {found}; this co reads {}",
                Version::ONE
            ))),
        }
    }
}
