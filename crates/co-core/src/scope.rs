//! What a change touches, as `scopes.toml` names it, and where.

use std::fmt;

use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    checked_text,
    text::one_line,
};

/// What a change touches, as the settings name it: `stored-shape`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ScopeName(String);

checked_text!(
    ScopeName,
    |text| {
        text.split('-')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
    },
    String,
    |text| format!("a scope is lower-case words joined by `-`: {text:?}")
);

/// A scope that a change is in, with the first line that puts it there.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct InScope {
    /// The scope.
    pub scope: ScopeName,
    /// The first line's file.
    pub file: String,
    /// Its number at the head; none for a removed line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// How many lines put it there.
    pub lines: usize,
    /// A hash of their texts, where another look has to tell whether they changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texts: Option<String>,
}

impl InScope {
    /// The same, known by `texts`, those of its lines in any order.
    pub fn known_by(self, mut texts: Vec<String>) -> InScope {
        texts.sort();
        let hash = Sha256::digest(texts.join("\n"));
        InScope {
            texts: Some(hex::encode(&hash[..8])),
            ..self
        }
    }
}

impl fmt::Display for InScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.scope, one_line(&self.file))?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        match self.lines - 1 {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// Where a change is in the scopes that call for an importance: each scope once for each of its files.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ScopePlaces(pub Vec<InScope>);

impl ScopePlaces {
    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether they are the same as `others`, wherever in its file the first line stands: a push moves lines.
    pub fn same(&self, others: &ScopePlaces) -> bool {
        let within = |some: &ScopePlaces, all: &ScopePlaces| {
            some.0.iter().all(|one| all.cover(one))
        };
        within(self, others) && within(others, self)
    }

    /// Whether `other` is one of them: its scope in its file, by the same lines.
    pub fn cover(&self, other: &InScope) -> bool {
        self.0.iter().any(|one| {
            one.scope == other.scope
                && one.file == other.file
                && one.lines == other.lines
                && one.texts == other.texts
        })
    }

    /// Whether its scope in its file is among them with as many lines, whatever they say.
    pub fn reach(&self, other: &InScope) -> bool {
        self.0.iter().any(|one| {
            one.scope == other.scope && one.file == other.file && one.lines >= other.lines
        })
    }
}

impl fmt::Display for ScopePlaces {
    /// Each with its first line, joined.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().enumerate().try_for_each(|(at, one)| {
            if at > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{one}")
        })
    }
}
