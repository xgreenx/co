//! How each repository merges: approvals.toml's `[gate.merge]`.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use serde::de::IgnoredAny;
use thiserror::Error;

use super::approvals::{Gate, GateName, GateRow};
use crate::company::{OWNER_WORD, role_or_owner};
use crate::globs::Globs;
use crate::subject::{Repo, RepoError};

/// The account that acts on a repo's PRs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Account {
    /// The company's GitHub App.
    App,
    /// The owner's.
    Owner,
}

impl TryFrom<String> for Account {
    type Error = UnknownWord;

    fn try_from(word: String) -> Result<Account, UnknownWord> {
        let word = role_or_owner(word);
        match word.as_str() {
            "app" => Ok(Account::App),
            OWNER_WORD => Ok(Account::Owner),
            _ => Err(UnknownWord { word, other: "app" }),
        }
    }
}

/// Who merges a repo's PRs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum MergedBy {
    /// The company, through the merge gate.
    Company,
    /// The owner.
    Owner,
}

impl TryFrom<String> for MergedBy {
    type Error = UnknownWord;

    fn try_from(word: String) -> Result<MergedBy, UnknownWord> {
        let word = role_or_owner(word);
        match word.as_str() {
            "company" => Ok(MergedBy::Company),
            OWNER_WORD => Ok(MergedBy::Owner),
            _ => Err(UnknownWord { word, other: "company" }),
        }
    }
}

/// A word of `[gate.merge]` that names neither the owner nor the company's side.
#[derive(Debug, Error)]
#[error("{word:?} is neither {other:?} nor {OWNER_WORD:?}")]
pub struct UnknownWord {
    word: String,
    other: &'static str,
}

/// The merge the company asks for in a repo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskedMethod {
    /// Each commit replayed on the base.
    Rebase,
    /// One commit of the whole change.
    Squash,
    /// A merge commit, which keeps each commit of the branch as it is.
    Merge,
}

impl fmt::Display for AskedMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AskedMethod::Rebase => "rebase",
            AskedMethod::Squash => "squash",
            AskedMethod::Merge => "merge commit",
        })
    }
}

/// A setting by repo: the repo's own row, else the `*` row.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "BTreeMap<String, T>")]
struct ByRepo<T> {
    rows: BTreeMap<Repo, T>,
    every: T,
}

/// Rows that name no setting for each repo.
#[derive(Debug, Error)]
enum ByRepoError {
    /// No row for a repo with none of its own.
    #[error("no \"*\" row, for each repo with none of its own")]
    NoEvery,
    /// A row's key names no repo.
    #[error(transparent)]
    Repo(#[from] RepoError),
}

impl<T: Copy> ByRepo<T> {
    fn of(&self, repo: &Repo) -> T {
        self.rows.get(repo).copied().unwrap_or(self.every)
    }
}

impl<T> TryFrom<BTreeMap<String, T>> for ByRepo<T> {
    type Error = ByRepoError;

    fn try_from(mut rows: BTreeMap<String, T>) -> Result<ByRepo<T>, ByRepoError> {
        let every = rows.remove("*").ok_or(ByRepoError::NoEvery)?;
        let rows = rows
            .into_iter()
            .map(|(repo, set)| Ok((repo.parse()?, set)))
            .collect::<Result<_, RepoError>>()?;
        Ok(ByRepo { rows, every })
    }
}

/// A test run a repository asks of a pull request that changes some of its paths (`[[gate.merge.tested]]`).
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "TestedRow")]
struct TestedRule {
    repo: Repo,
    globs: Globs,
    run: String,
}

#[derive(Deserialize)]
struct TestedRow {
    repo: Repo,
    globs: Vec<String>,
    run: String,
}

/// A row of `[[gate.merge.tested]]` that asks nothing a merge line can answer.
#[derive(Debug, Error)]
enum TestedError {
    /// Every text would name it.
    #[error("a tested row of {0} names no run")]
    NoRun(Repo),
    /// A glob does not read.
    #[error("a tested row's glob: {0}")]
    Glob(#[from] globset::Error),
}

impl TryFrom<TestedRow> for TestedRule {
    type Error = TestedError;

    fn try_from(TestedRow { repo, globs, run }: TestedRow) -> Result<TestedRule, TestedError> {
        if run.trim().is_empty() {
            return Err(TestedError::NoRun(repo));
        }
        Ok(TestedRule {
            repo,
            globs: Globs::new(globs)?,
            run,
        })
    }
}

/// How each repository merges (`[gate.merge]`).
#[derive(Clone, Debug, Deserialize)]
pub struct MergeTable {
    opener: ByRepo<Account>,
    merger: ByRepo<MergedBy>,
    method: ByRepo<AskedMethod>,
    retargeter: ByRepo<Account>,
    #[serde(default)]
    tested: Vec<TestedRule>,
}

impl MergeTable {
    /// Whose account opens the repo's PRs: the owner's where a squash would make the App the author on main.
    pub fn opener_of(&self, repo: &Repo) -> Account {
        self.opener.of(repo)
    }

    /// Who merges the repo's PRs.
    pub fn merger_of(&self, repo: &Repo) -> MergedBy {
        self.merger.of(repo)
    }

    /// How the repo's PRs merge.
    pub fn method_of(&self, repo: &Repo) -> AskedMethod {
        self.method.of(repo)
    }

    /// Whose account moves the repo's PR bases: the App's, so the PR's author runs `gh pr edit --base`, or the owner's.
    pub fn retargeter_of(&self, repo: &Repo) -> Account {
        self.retargeter.of(repo)
    }

    /// Whether some paths of the repo ask a test run of a pull request that changes them.
    pub fn asks_runs(&self, repo: &Repo) -> bool {
        self.tested.iter().any(|rule| rule.repo == *repo)
    }

    /// The test runs a change of `paths` in the repo asks for that `text` does not name, in the table's order.
    pub fn unnamed_runs(&self, repo: &Repo, paths: &[&str], text: &str) -> Vec<String> {
        self.tested
            .iter()
            .filter(|rule| rule.repo == *repo && !text.contains(&rule.run))
            .filter(|rule| paths.iter().any(|path| rule.globs.holds(path)))
            .map(|rule| rule.run.clone())
            .collect()
    }
}

/// approvals.toml read for its merge gate alone.
#[derive(Deserialize)]
pub(crate) struct MergeFile {
    pub(crate) gate: MergeGate,
}

/// The merge gate's place in [`MergeFile`].
#[derive(Deserialize)]
pub(crate) struct MergeGate {
    pub(crate) merge: MergeRow,
}

/// approvals.toml read for the names of its merge gate's fields alone.
#[derive(Deserialize)]
pub(crate) struct MergeFieldsFile {
    #[expect(dead_code, reason = "reading it refuses a field no one here knows")]
    gate: MergeFieldsGate,
}

/// The merge gate's place in [`MergeFieldsFile`].
#[derive(Deserialize)]
struct MergeFieldsGate {
    #[expect(dead_code, reason = "reading it refuses a field no one here knows")]
    merge: MergeFields,
}

/// Every field a `[gate.merge]` may hold. [`MergeRow`] reads past one it does not know, which may be the one that
/// forbids a merge.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "reading it refuses a field no one here knows")]
struct MergeFields {
    owners: IgnoredAny,
    requires: IgnoredAny,
    opener: IgnoredAny,
    merger: IgnoredAny,
    method: IgnoredAny,
    retargeter: IgnoredAny,
    #[serde(default)]
    tested: Vec<TestedFields>,
    /// The paths a merger judges by hand, as are the two below.
    admin_code: Option<IgnoredAny>,
    routine: Option<IgnoredAny>,
    never: Option<IgnoredAny>,
}

/// Every field a `[[gate.merge.tested]]` may hold.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "reading it refuses a field no one here knows")]
struct TestedFields {
    repo: IgnoredAny,
    globs: IgnoredAny,
    run: IgnoredAny,
}

#[derive(Deserialize)]
pub(crate) struct MergeRow {
    #[serde(flatten)]
    gate: GateRow,
    #[serde(flatten)]
    table: MergeTable,
}

impl MergeRow {
    pub(crate) fn split(self) -> (Gate, MergeTable) {
        (self.gate.gate(GateName::Merge), self.table)
    }
}
