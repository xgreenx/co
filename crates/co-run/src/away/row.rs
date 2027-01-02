//! What the runs of a repository need of the other machine: a row of `server.toml`. The caller knows the words that a member
//! typed, so it picks what they need, and the machine sets all that comes.

use std::{
    collections::BTreeMap,
    iter,
    path::PathBuf,
};

use co_core::{
    Repo,
    checked_text,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

/// A name or a version, which is one word of a shell and one part of a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Name(String);

/// Why a word is no name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no name: letters, digits and `.+_-`, a letter or digit first")]
pub struct NoName(String);

checked_text!(
    Name,
    |text| {
        text.starts_with(|sign: char| sign.is_ascii_alphanumeric())
            && text
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || ".+_-".contains(sign))
    },
    NoName,
    NoName
);

/// A regular expression.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pattern(String);

/// Why a text is no pattern.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no regular expression")]
pub struct NoPattern(String);

checked_text!(
    Pattern,
    |text| Regex::new(text).is_ok(),
    NoPattern,
    NoPattern
);

impl Pattern {
    /// Whether one of `lines` has it.
    fn is_in(&self, lines: &[String]) -> bool {
        Regex::new(&self.0)
            .is_ok_and(|pattern| lines.iter().any(|line| pattern.is_match(line)))
    }
}

/// What the runs of one repository need.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryRow {
    /// The Rust toolchain, in place of the one that a `rust-toolchain.toml` names.
    pub toolchain: Option<Name>,
    /// The versions of its tools.
    #[serde(default)]
    pub tools: BTreeMap<Name, Name>,
    /// The variables of its runs.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// What stands before its command starts, in this order.
    #[serde(default)]
    pub made: Vec<Made>,
    /// The variable that names an empty database of the run's folder, where it needs one.
    pub database: Option<Name>,
    /// The address of the server on which that database is made, up to the name.
    pub databases: Option<String>,
    /// A name that one run holds at a time, such as a port that the tests fix.
    pub alone: Option<Name>,
    /// The pattern of the commands that need `alone`, as [`Made::when`] has it.
    pub alone_when: Option<Pattern>,
}

/// What a command makes from files, again only once these changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    /// The files and folders. Where the repository has none of them, nothing is made.
    pub from: Vec<PathBuf>,
    /// The command, for a shell.
    pub run: String,
    /// The pattern of the commands that need it, each one without it: on the words a member typed.
    pub when: Option<Pattern>,
}

impl RepositoryRow {
    /// This row over the `usual` one: a tool and a variable by its name, and what is made as a whole.
    fn over(&self, usual: &RepositoryRow) -> RepositoryRow {
        let mut row = usual.clone();
        row.tools.extend(self.tools.clone());
        row.env.extend(self.env.clone());
        if !self.made.is_empty() {
            row.made.clone_from(&self.made);
        }
        if self.alone.is_some() {
            row.alone.clone_from(&self.alone);
            row.alone_when.clone_from(&self.alone_when);
        }
        RepositoryRow {
            toolchain: self.toolchain.clone().or(row.toolchain),
            database: self.database.clone().or(row.database),
            databases: self.databases.clone().or(row.databases),
            ..row
        }
    }

    /// What of it one of `commands` needs, each in the words that a member typed.
    pub(crate) fn needed_by<'c>(
        &self,
        commands: impl Iterator<Item = &'c [String]>,
    ) -> RepositoryRow {
        let lines: Vec<String> = commands.map(|words| words.join(" ")).collect();
        let needs =
            |when: &Option<Pattern>| when.as_ref().is_none_or(|when| when.is_in(&lines));
        let mut row = self.clone();
        row.made.retain(|made| needs(&made.when));
        row.alone = row.alone.filter(|_| needs(&self.alone_when));
        row
    }
}

/// What the runs of all repositories need.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// What stands under the row of each repository, and alone for one without a row.
    pub usual: RepositoryRow,
    /// The rows.
    pub each: BTreeMap<Repo, RepositoryRow>,
}

impl Rows {
    /// What a run of `command` of `repo` holds while it runs, so that no other goes beside it.
    pub fn held_by(&self, repo: &Repo, command: &[String]) -> Option<Name> {
        self.of(repo).needed_by(iter::once(command)).alone
    }

    /// What the runs of `repo` need.
    pub(crate) fn of(&self, repo: &Repo) -> RepositoryRow {
        match self.each.get(repo) {
            Some(row) => row.over(&self.usual),
            None => self.usual.clone(),
        }
    }
}
