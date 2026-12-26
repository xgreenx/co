//! What a lint finds in a change.

use std::fmt;

use co_core::checked_text;
use serde::{
    Deserialize,
    Serialize,
};

/// A lint's name: `free-function`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct LintName(String);

checked_text!(
    LintName,
    |text| text
        .split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase())),
    String,
    |text| format!("a lint's name is lower-case words joined by `-`: {text:?}")
);

impl LintName {
    /// That of a lint the program itself holds.
    pub(crate) fn fixed(name: &'static str) -> LintName {
        LintName(name.to_owned())
    }

    /// Its text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A place in a changed file that a lint asks about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    /// Its line in the file after the change, from 1.
    pub line: usize,
    /// What it is known by at a later head, where its line may have moved: `Last::branch`. An answer stays with it.
    pub key: String,
    /// One sentence that says what was found.
    pub says: String,
}

/// A find with its file and the lint that made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The lint.
    pub lint: LintName,
    /// The file's path after the change.
    pub file: String,
    /// What it found there.
    #[serde(flatten)]
    pub find: Find,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Found {
            lint: _,
            file,
            find: Find { line, says, .. },
        } = self;
        write!(f, "{file}:{line}: {says}")
    }
}
