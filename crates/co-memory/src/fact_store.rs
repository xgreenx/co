//! The facts a worker's searches read, the passages a search ranks, and a fact added to them.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fact::{Cite, Fact, FactId, FactKind, Facts};
use crate::rank::SearchError;

/// What a passage is of.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PassageOf {
    /// A fact: its text, reason, the names it is about and the situations it applies in.
    Fact(FactId),
    /// An entity, by its name: its kind, aliases and note. It ranks beside the facts and leaves the list after fusion.
    Entity(String),
}

/// A text a search embeds and ranks, in the memory graph's search index form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    /// What it is of.
    pub of: PassageOf,
    /// The text.
    pub text: String,
}

/// A fact before the store numbers it, as the memory queue's model writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFact {
    /// The queue item it comes from, which makes a retried add store it once.
    pub key: String,
    /// What it is.
    pub kind: FactKind,
    /// The fact.
    pub text: String,
    /// Its reason, when it has one.
    #[serde(default)]
    pub because: Option<String>,
    /// The decision it records, `P-…` or `D-…`.
    #[serde(default)]
    pub decision: Option<String>,
    /// Where it comes from, each with its line's text.
    pub cites: Vec<Cite>,
    /// The people, repositories, tools and terms it is about, which its passage names.
    #[serde(default)]
    pub about: Vec<String>,
    /// The situations it applies in, which its passage names.
    #[serde(default)]
    pub situations: Vec<String>,
    /// Phrases a turn needing it would say, ranked apart from its passage.
    #[serde(default)]
    pub triggers: Vec<String>,
}

/// The facts, their passages and their triggers, append-only: a fact's id and text never change. A loaded store holds
/// the facts as they stood at its generation; `add` appends under the store's lock, and a reader whose generation is
/// behind loads again.
pub trait FactStore: Facts {
    /// One passage per fact and one per entity, as the search index holds them.
    fn passages(&self) -> &[Passage];

    /// Every fact's triggers, one a passage, ranked apart from the passages.
    fn triggers(&self) -> &[Passage];

    /// Adds a fact under the next free id, read under the lock, with its passage and triggers, and stamps its day; the
    /// stored fact. A key already stored returns that fact.
    fn add(&mut self, fact: NewFact) -> Result<Fact, FactStoreError>;
}

/// A store read or write that failed.
#[derive(Debug, thiserror::Error)]
pub enum FactStoreError {
    /// The store's files.
    #[error("fact store: {0}")]
    Io(#[from] io::Error),
    /// A stored line that does not parse.
    #[error("fact store line: {0}")]
    Json(#[from] serde_json::Error),
    /// The export or its situations file, read for the passages.
    #[error("fact store passages: {0}")]
    Passages(#[from] SearchError),
    /// A store file that did not read.
    #[error("fact store: {}: {source}", path.display())]
    File {
        /// The file, or the store's folder for a read of all three.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A store file's line that does not parse.
    #[error("fact store: {} line {number}: {source}", path.display())]
    Line {
        /// The file.
        path: PathBuf,
        /// The line's number, from 1.
        number: usize,
        /// Why.
        source: serde_json::Error,
    },
}
