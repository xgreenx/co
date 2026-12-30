//! Which build of co this program is, as `co --version` names it.

use std::fmt::{
    self,
    Display,
    Formatter,
};

use co_core::Sha;
use jiff::Timestamp;

/// What a program was built from. The commit is its short name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance<'a> {
    /// A development build.
    Development {
        /// As `Cargo.toml` says it.
        number: &'a str,
    },
    /// A release build.
    Version {
        /// As `Cargo.toml` says it.
        number: &'a str,
        /// None where git knew no commit.
        commit: Option<&'a str>,
    },
    /// The latest state of `main`, between two numbers.
    Main {
        /// The one it was built at.
        commit: &'a str,
    },
}

impl Provenance<'static> {
    /// This program's, as `build.rs` found it.
    pub fn here() -> Self {
        let number = env!("CARGO_PKG_VERSION");
        let commit = Some(env!("CO_COMMIT")).filter(|commit| !commit.is_empty());
        match (env!("CO_BUILT_AS"), commit) {
            ("development", _) => Self::Development { number },
            ("main", Some(commit)) => Self::Main { commit },
            _ => Self::Version { number, commit },
        }
    }
}

impl<'a> Provenance<'a> {
    /// The commit it was built at; none for a development build, or where git knew none.
    pub fn commit(&self) -> Option<&'a str> {
        match *self {
            Self::Development { .. } => None,
            Self::Version { commit, .. } => commit,
            Self::Main { commit } => Some(commit),
        }
    }
}

/// The whole name of the commit this program was built from; none for a development build, or where git knew no commit.
pub(crate) fn whole_commit() -> Option<Sha> {
    env!("CO_COMMIT_WHOLE").parse().ok()
}

/// The time of the commit this program was built from; none for a development build, or where git knew no commit.
pub(crate) fn committed() -> Option<Timestamp> {
    env!("CO_COMMIT_TIME").parse().ok()
}

impl Display for Provenance<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Development { number } => write!(f, "{number} (dev)"),
            Self::Version {
                number,
                commit: Some(commit),
            } => write!(f, "{number} ({commit})"),
            Self::Version {
                number,
                commit: None,
            } => f.write_str(number),
            Self::Main { commit } => write!(f, "main at {commit}"),
        }
    }
}
