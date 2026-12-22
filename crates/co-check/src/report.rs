//! What a check prints: a line per value, and whether every value holds.

use std::fmt;
use std::sync::LazyLock;

use co_core::RunError;
use co_github::GitHubError;
use regex::Regex;

/// What an error may carry and a report must not: an endpoint with its key, an AWS account.
static PRIVATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+://\S+|\b\d{12}\b").expect("a valid pattern"));

/// Why a value could not be read, with every endpoint and AWS account taken out.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unread(String);

impl Unread {
    /// The error that `why` says.
    pub fn new(why: impl fmt::Display) -> Unread {
        Unread(PRIVATE.replace_all(&why.to_string(), "<removed>").into_owned())
    }
}

impl From<RunError> for Unread {
    fn from(error: RunError) -> Unread {
        Unread::new(error)
    }
}

impl From<GitHubError> for Unread {
    fn from(error: GitHubError) -> Unread {
        Unread::new(error)
    }
}

/// One value of a live system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    /// Its name.
    pub name: &'static str,
    /// What it is to show.
    pub expected: &'static str,
    /// What was read.
    pub read: Result<String, Unread>,
}

impl Value {
    /// Whether it was read and shows what it is to show.
    pub fn holds(&self) -> bool {
        self.read.as_deref() == Ok(self.expected)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Value { name, expected, read } = self;
        match read {
            Ok(got) if self.holds() => write!(f, "ok     {name}: expected {expected}, read {got}"),
            Ok(got) => write!(f, "DIFF   {name}: expected {expected}, read {got}"),
            Err(why) => write!(f, "UNREAD {name}: expected {expected}, read {why}"),
        }
    }
}

/// A check's values, in the order it prints them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report(pub Vec<Value>);

impl Report {
    /// Whether every value holds.
    pub fn holds(&self) -> bool {
        self.0.iter().all(Value::holds)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|value| writeln!(f, "{value}"))
    }
}
