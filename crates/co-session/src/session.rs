//! A Claude Code session's id.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A Claude Code session id: the uuid that names the session's transcript, `<id>.jsonl`. In JSON it is that string,
/// read only as `FromStr` reads it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionId(String);

/// Why a text is no session id.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("a Claude session id is a lowercase uuid, 8-4-4-4-12 hex digits; got {0} characters that are not")]
pub struct SessionIdError(usize);

impl SessionId {
    /// The transcript's file name, `<id>.jsonl`.
    pub fn file_name(&self) -> String {
        format!("{}.jsonl", self.0)
    }
}

impl FromStr for SessionId {
    type Err = SessionIdError;

    /// Only a lowercase uuid parses, so the id names one file in a project folder and never a path, a parent or a
    /// glob.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
        let groups: Vec<&str> = text.split('-').collect();
        let shaped = groups.len() == GROUPS.len()
            && groups.iter().zip(GROUPS).all(|(group, len)| {
                group.len() == len && group.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
        if shaped {
            Ok(Self(text.to_owned()))
        } else {
            Err(SessionIdError(text.len()))
        }
    }
}

impl TryFrom<String> for SessionId {
    type Error = SessionIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<SessionId> for String {
    fn from(id: SessionId) -> String {
        id.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
