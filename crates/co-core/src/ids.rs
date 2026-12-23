//! The names co passes between its crates and over the daemon's socket: a task, a member and a company session.
//! Each parses only in the spelling the store gives it, so a text over the socket cannot name a folder under another
//! spelling.

use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::pattern;
use crate::refusal::Refusal;

static TASK: LazyLock<Regex> = pattern!(r"^T-[0-9]{4,}$");
/// A task's id anywhere in a text.
static TASK_IN: LazyLock<Regex> = pattern!(r"\bT-[0-9]{4,}\b");
static SESSION: LazyLock<Regex> =
    pattern!(r"^(?:local_[a-z0-9][a-z0-9-]*|[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$");

/// One part of a path: no separator, and no `.` or `-` first, so it is neither a hidden folder, a parent nor an option.
static MEMBER: LazyLock<Regex> = pattern!(r"^[A-Za-z0-9][A-Za-z0-9._-]*$");

/// One part of an address, as a page's path has it.
static PROVIDER: LazyLock<Regex> = pattern!(r"^[a-z0-9][a-z0-9-]*$");
/// What OpenID Connect allows for a subject.
static ACCOUNT: LazyLock<Regex> = pattern!(r"^[!-~]{1,255}$");

/// A text that is not a name or a number of these in the store's spelling.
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

impl TaskId {
    /// The ids `text` names, in its order.
    pub fn named_in(text: &str) -> impl Iterator<Item = TaskId> {
        TASK_IN.find_iter(text).map(|id| TaskId(id.as_str().to_owned()))
    }
}

/// A member's name on the staff, a standing address such as `manager`, or the session of a member without a name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MemberName(String);

/// A company session: `local_<id>` or a bare uuid, the id the staff log and every message carry.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CompanySession(String);

/// The name of a provider that vouches for an account, such as `google`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProviderId(String);

/// The number a provider gives an account: 1 to 255 visible ASCII characters, whatever they mean there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AccountNumber(String);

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
checked_id!(MemberName, MEMBER, "member's name");
checked_id!(CompanySession, SESSION, "company session");
checked_id!(ProviderId, PROVIDER, "provider's name");
checked_id!(AccountNumber, ACCOUNT, "account's number");

/// A session names a member that has no other name: its spelling is one of a name's.
impl From<&CompanySession> for MemberName {
    fn from(session: &CompanySession) -> MemberName {
        MemberName(session.0.clone())
    }
}
