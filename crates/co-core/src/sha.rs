//! The name git gives a commit or a tree, and the one of origin's main.

use std::{
    fmt,
    str::FromStr,
};

use serde::{
    Deserialize,
    Serialize,
};

/// origin's main as last fetched, by its full name: git reads `origin/main` as a tag or a local branch first.
pub const ORIGIN_MAIN: &str = "refs/remotes/origin/main";
/// The main branch of a checkout, by its full name.
pub(crate) const LOCAL_MAIN: &str = "refs/heads/main";

/// The branch that origin calls its main one, as the clone was told.
pub const ORIGIN_HEAD: &str = "refs/remotes/origin/HEAD";

/// The full sha of a commit or a tree: 40 hex digits. Any case reads, and it is kept in lowercase, as git prints it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Sha(String);

/// A text that is not 40 hex digits.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a sha: 40 hex digits")]
pub struct NotASha;

impl Sha {
    /// Its 40 digits.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A commit's name as a message shows it.
pub trait ShortSha {
    /// Its first seven characters, or all of a shorter text.
    fn short_sha(&self) -> &str;
}

impl ShortSha for str {
    fn short_sha(&self) -> &str {
        self.get(..7).unwrap_or(self)
    }
}

impl ShortSha for Sha {
    fn short_sha(&self) -> &str {
        self.0.short_sha()
    }
}

impl FromStr for Sha {
    type Err = NotASha;

    fn from_str(sha: &str) -> Result<Sha, NotASha> {
        if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Sha(sha.to_ascii_lowercase()))
        } else {
            Err(NotASha)
        }
    }
}

impl fmt::Display for Sha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

crate::as_text!(Sha);
