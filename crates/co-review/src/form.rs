//! The entries of a review as its file holds them. Each is read by itself, so that one refusal names every gap of the file,
//! and one that its reviewer filled in is kept as they wrote it.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use serde_json::value::RawValue;
use thiserror::Error;

/// A field that is missing, unknown or of another type.
#[derive(Debug, Error)]
#[error("the findings{at}: {source}")]
pub struct WrongField {
    /// The field, from the document's root: `.findings[0].fix`, or empty for the document.
    at: String,
    /// What reading it said.
    source: serde_json::Error,
}

/// Every wrong field of a document, a line each.
#[derive(Debug, Error)]
pub struct WrongFields(Vec<WrongField>);

impl fmt::Display for WrongFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let each: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&each.join("\n"))
    }
}

impl From<serde_path_to_error::Error<serde_json::Error>> for WrongFields {
    fn from(error: serde_path_to_error::Error<serde_json::Error>) -> WrongFields {
        WrongFields(vec![WrongField::under("", error)])
    }
}

impl WrongField {
    /// The field that `error` names below `root`.
    fn under(
        root: &str,
        error: serde_path_to_error::Error<serde_json::Error>,
    ) -> WrongField {
        let below = error.path().to_string();
        let at = match below.as_str() {
            "." => root.to_owned(),
            entry if entry.starts_with('[') => format!("{root}{entry}"),
            field => format!("{root}.{field}"),
        };
        WrongField {
            at,
            source: error.into_inner(),
        }
    }
}

/// The document of a review, whose entries are not read yet.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entries {
    pub(crate) decision: Box<RawValue>,
    pub(crate) read: Box<RawValue>,
    pub(crate) findings: Vec<Box<RawValue>>,
    pub(crate) components: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) prior: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) lifts: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) answered: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) answers: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) own: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) traces: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) bonds: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) back: Option<Box<RawValue>>,
}

/// Reads entries, and gathers what is wrong with them.
#[derive(Debug, Default)]
pub(crate) struct Gaps(Vec<WrongField>);

impl Gaps {
    /// The entry `raw` at `at`; none where it is wrong.
    pub(crate) fn one<T: DeserializeOwned>(
        &mut self,
        at: &str,
        raw: &RawValue,
    ) -> Option<T> {
        let mut json = serde_json::Deserializer::from_str(raw.get());
        match serde_path_to_error::deserialize(&mut json) {
            Ok(entry) => Some(entry),
            Err(error) => {
                self.0.push(WrongField::under(at, error));
                None
            }
        }
    }

    /// Those of the entries `raw` of the list `name` that read.
    pub(crate) fn list<T: DeserializeOwned>(
        &mut self,
        name: &str,
        raw: &[Box<RawValue>],
    ) -> Vec<T> {
        let entries = raw.iter().enumerate();
        entries
            .filter_map(|(at, raw)| self.one(&format!(".{name}[{at}]"), raw))
            .collect()
    }

    /// `whole`, where no entry is wrong.
    pub(crate) fn none_in<T>(self, whole: Option<T>) -> Result<T, WrongFields> {
        match whole.filter(|_| self.0.is_empty()) {
            Some(whole) => Ok(whole),
            None => Err(WrongFields(self.0)),
        }
    }
}
