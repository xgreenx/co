//! The names co passes between its crates and over the daemon's socket: a task, a member and a company session.
//! A task id and a session parse only in the spelling the store gives them, so a member's text over the socket
//! cannot name a folder under another spelling.

use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::refusal::Refusal;

static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^T-[0-9]{4,}$").expect("a valid pattern"));
static SESSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:local_[a-z0-9][a-z0-9-]*|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$").expect("a valid pattern")
});

/// A text that is not a task id or a company session in the store's spelling.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a {what}: {text:?}")]
pub struct IdError {
    what: &'static str,
    text: String,
}

impl From<IdError> for Refusal {
    fn from(error: IdError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// A task's id: `T-` and four or more digits, as the store spells its folders. The Mac's disk ignores
/// case, so the same digits after `t-` would open the task's folder under a name it never had.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TaskId(String);

/// A member's name on the staff, or a standing address such as `manager`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MemberName(pub String);

/// A company session: `local_<id>` or a bare uuid, the id the staff log and every message carry.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CompanySession(String);

macro_rules! checked_id {
    ($id:ident, $pattern:ident, $what:literal) => {
        impl $id {
            /// The id as the store spells it.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $id {
            type Err = IdError;

            fn from_str(text: &str) -> Result<$id, IdError> {
                if $pattern.is_match(text) {
                    Ok($id(text.to_owned()))
                } else {
                    Err(IdError {
                        what: $what,
                        text: text.to_owned(),
                    })
                }
            }
        }

        impl TryFrom<String> for $id {
            type Error = IdError;

            fn try_from(text: String) -> Result<$id, IdError> {
                text.parse()
            }
        }

        impl From<$id> for String {
            fn from(id: $id) -> String {
                id.0
            }
        }

        impl fmt::Display for $id {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

checked_id!(TaskId, TASK, "task id");
checked_id!(CompanySession, SESSION, "company session");
