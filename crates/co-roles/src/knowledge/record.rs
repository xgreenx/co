//! A decision record: one cited statement, at a key, in a repository's or a project's folder.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::LazyLock,
};

use co_core::{
    RoleSettings,
    company::OWNER_WORD,
    pattern,
};
use jiff::civil::Date;
use regex::Regex;
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use thiserror::Error;

use super::{
    checkout::FileText,
    citation::{
        CONTROL,
        Citation,
        CitationError,
        RawCitation,
    },
    scope::{
        NoLayer,
        Scope,
    },
    words::Words,
};

/// The record format this checker reads.
const FORMAT_VERSION: u64 = 1;
/// A key's longest length in characters.
const KEY_CHARS: usize = 100;
/// A statement's longest length in characters.
const STATEMENT_CHARS: usize = 300;
/// How much of a key a refusal quotes, in characters.
const QUOTED_CHARS: usize = 60;
/// Who may write a record beside the roles `roles.toml` lets: the owner, and the one who tends the records.
const WRITERS: [&str; 2] = [OWNER_WORD, "curator"];

static KEY: LazyLock<Regex> = pattern!(r"^[a-z0-9][a-z0-9-]*(/[a-z0-9][a-z0-9-]*)*$");

/// Why a file under the knowledge root is no record.
#[derive(Debug, Error)]
pub(crate) enum RecordError {
    /// Its folder is no layer.
    #[error(transparent)]
    Layer(#[from] NoLayer),
    /// Its text is no record's JSON.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Its format is one a newer checker reads.
    #[error("format v{0} needs a newer checker")]
    Format(u64),
    /// Fields that break a record's rules.
    #[error("{0}")]
    Fields(FieldErrors),
}

/// Every field of a record that breaks its rules, in the order checked, shown joined by `; `.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldErrors(Vec<FieldError>);

impl fmt::Display for FieldErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, error) in self.0.iter().enumerate() {
            if n > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

/// A field of a record that breaks its rules.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(crate) enum FieldError {
    /// A key that is no lowercase path, or too long, by its first characters.
    #[error("key {0:?} is not a lowercase path of at most {KEY_CHARS} chars")]
    Key(String),
    /// A statement holding a control character.
    #[error("statement holds a control character")]
    Control,
    /// A statement longer than a record's, by its length in characters.
    #[error("statement is {0} chars, over {STATEMENT_CHARS}")]
    Long(usize),
    /// A date that is not `YYYY-MM-DD`.
    #[error("date {0:?} is not YYYY-MM-DD")]
    Date(String),
    /// An author who may write none.
    #[error("author {0:?} is not a role that writes records (`records` in roles.toml)")]
    Author(String),
    /// No citation at all.
    #[error("no citation")]
    NoCitation,
    /// A citation that cannot be one.
    #[error(transparent)]
    Citation(#[from] CitationError),
}

/// A record file's format version, read before the rest: a newer format may change any other field.
#[derive(Deserialize)]
struct Version {
    v: Option<u64>,
}

/// A record file as written.
#[derive(Deserialize)]
struct RawRecord {
    key: String,
    statement: String,
    // Read for its type alone: the reviewer reads why, and nothing checks the rules a record names.
    #[serde(rename = "why")]
    _why: String,
    citations: Vec<RawCitation>,
    #[serde(rename = "rules")]
    _rules: Vec<IgnoredAny>,
    date: String,
    author: String,
    supersedes: Vec<String>,
}

/// A decision record.
#[derive(Clone, Debug)]
pub struct Record {
    /// Its path under the knowledge root, without `.json`.
    pub id: String,
    /// Where it holds, from its folder.
    pub scope: Scope,
    /// What it answers, a lowercase path.
    pub key: String,
    /// The answer, one line.
    pub statement: String,
    /// What shows it holds.
    pub citations: Vec<Citation>,
    /// The ids of the records it replaces.
    pub supersedes: Vec<String>,
    /// The statement's words, which every comparison reads.
    words: Words,
}

impl Record {
    /// The record `file` holds, its path relative to the knowledge root; or why it is none. A role writes one where
    /// `roles` lets it.
    pub(crate) fn of(
        file: FileText<'_>,
        roles: &BTreeMap<String, RoleSettings>,
    ) -> Result<Record, RecordError> {
        let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", file.path));
        let parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
        let scope = Scope::of(&parts)?;
        let version: Version = serde_json::from_str(file.text)?;
        if let Some(v) = version.v.filter(|v| *v != FORMAT_VERSION) {
            return Err(RecordError::Format(v));
        }
        let raw: RawRecord = serde_json::from_str(file.text)?;
        let mut problems = Vec::new();
        if raw.key.chars().count() > KEY_CHARS || !KEY.is_match(&raw.key) {
            problems.push(FieldError::Key(
                raw.key.chars().take(QUOTED_CHARS).collect(),
            ));
        }
        if CONTROL.is_match(&raw.statement) {
            problems.push(FieldError::Control);
        }
        let length = raw.statement.chars().count();
        if length > STATEMENT_CHARS {
            problems.push(FieldError::Long(length));
        }
        if Date::strptime("%Y-%m-%d", &raw.date).is_err() {
            problems.push(FieldError::Date(raw.date));
        }
        let writes = roles.get(&raw.author).is_some_and(|role| role.records);
        if !writes && !WRITERS.contains(&raw.author.as_str()) {
            problems.push(FieldError::Author(raw.author));
        }
        if raw.citations.is_empty() {
            problems.push(FieldError::NoCitation);
        }
        let mut citations = Vec::new();
        for (n, raw) in raw.citations.into_iter().enumerate() {
            match Citation::of(raw, n + 1) {
                Ok(citation) => citations.push(citation),
                Err(problem) => problems.push(problem.into()),
            }
        }
        if !problems.is_empty() {
            return Err(RecordError::Fields(FieldErrors(problems)));
        }
        let id = format!("{folder}/{}", name.strip_suffix(".json").unwrap_or(name));
        Ok(Record {
            id,
            scope,
            key: raw.key,
            words: Words::of(&raw.statement),
            statement: raw.statement,
            citations,
            supersedes: raw.supersedes,
        })
    }

    /// The statement's words.
    pub fn words(&self) -> &Words {
        &self.words
    }

    /// The file lines it cites: repository, path and line.
    pub(crate) fn file_anchors(&self) -> BTreeSet<(&str, &str, usize)> {
        self.citations
            .iter()
            .filter_map(|c| match c {
                Citation::File(q) => Some((q.repo.as_str(), q.path.as_str(), q.line)),
                _ => None,
            })
            .collect()
    }
}
