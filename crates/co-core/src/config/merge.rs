//! How each repository merges: approvals.toml's `[gate.merge]`.

mod by_itself;
mod ruling;

use std::{
    collections::BTreeMap,
    fmt,
};

use serde::Deserialize;
use thiserror::Error;

use super::{
    Group,
    Positions,
    Switches,
    approvals::{
        Gate,
        GateName,
        GateRow,
    },
};
use crate::{
    MANAGER,
    TestLanguage,
    company::OWNER_WORD,
    globs::Globs,
    subject::{
        Repo,
        RepoError,
    },
};

pub use by_itself::ByHand;
use by_itself::SelfMerges;
use ruling::Rulings;
pub use ruling::{
    Changed,
    Critical,
    HeldBy,
    LeftToManager,
    Ruling,
};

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
        match word.as_str() {
            "app" => Ok(Account::App),
            OWNER_WORD => Ok(Account::Owner),
            _ => Err(UnknownWord {
                word,
                other: r#""app""#,
            }),
        }
    }
}

/// Who merges a repo's PRs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
enum MergedBy {
    /// The company, through the merge gate.
    Company,
    /// A manager, who judges whether a merge needs the owner; what `never`, `marked` and `asked` hold stays the owner's.
    Manager,
    /// The owner.
    Owner,
}

impl TryFrom<String> for MergedBy {
    type Error = UnknownWord;

    fn try_from(word: String) -> Result<MergedBy, UnknownWord> {
        match word.as_str() {
            "company" => Ok(MergedBy::Company),
            MANAGER => Ok(MergedBy::Manager),
            OWNER_WORD => Ok(MergedBy::Owner),
            _ => Err(UnknownWord {
                word,
                other: r#""company", "manager""#,
            }),
        }
    }
}

/// A word of `[gate.merge]` that names neither the owner nor the company's side.
#[derive(Debug, Error)]
#[error("{word:?} is neither {other} nor {OWNER_WORD:?}")]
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
pub(crate) struct ByRepo<T> {
    rows: BTreeMap<Repo, T>,
    every: T,
}

/// Rows that name no setting for each repo.
#[derive(Debug, Error)]
pub enum ByRepoError {
    /// No row for a repo with none of its own.
    #[error("no \"*\" row, for each repo with none of its own")]
    NoEvery,
    /// A row's key names no repo.
    #[error(transparent)]
    Repo(#[from] RepoError),
}

impl<T> ByRepo<T> {
    /// `set` for each repo.
    pub(crate) fn every(set: T) -> ByRepo<T> {
        ByRepo {
            rows: BTreeMap::new(),
            every: set,
        }
    }

    pub(crate) fn of(&self, repo: &Repo) -> &T {
        self.rows.get(repo).unwrap_or(&self.every)
    }

    /// Each setting it holds.
    pub(crate) fn sets(&self) -> impl Iterator<Item = &T> {
        self.rows.values().chain([&self.every])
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

/// The test runs that a merge asks for (`[[gate.merge.tested]]`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(try_from = "Vec<TestedRow>")]
struct Tested {
    /// Those of the repositories that a row names.
    rules: Vec<TestedRule>,
    /// Whether every other repository is asked for a run of all its tests, by the row of `*`.
    every_test: bool,
}

/// A test run a repository asks of a change of some of its paths.
#[derive(Clone, Debug)]
struct TestedRule {
    repo: Repo,
    /// The folder of the project that it speaks of, as [`TestedRun::folder`] has it; none for the whole repository.
    folder: Option<String>,
    globs: Globs,
    /// None for a folder without tests.
    run: Option<String>,
}

/// A run that a row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestedRun<'t> {
    /// Where it starts: `""` for the top of the repository, else a folder that ends with `/`.
    pub folder: &'t str,
    /// The command.
    pub run: &'t str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestedRow {
    repo: String,
    folder: Option<String>,
    globs: Option<Vec<String>>,
    run: Option<String>,
}

/// A row of `[[gate.merge.tested]]` that asks nothing a merge line can answer.
#[derive(Debug, Error)]
enum TestedError {
    /// Every text would name it.
    #[error("a tested row of {0} names no run")]
    NoRun(Repo),
    /// It would ask for its run at no change.
    #[error("a tested row of {0} names no globs")]
    NoGlobs(Repo),
    /// One command fits no two projects.
    #[error(
        "the tested row of \"*\" asks for every test, so it names no folder, no globs and no run"
    )]
    Every,
    /// Its repository does not read.
    #[error(transparent)]
    Repo(#[from] RepoError),
    /// A glob does not read.
    #[error("a tested row's glob: {0}")]
    Glob(#[from] globset::Error),
}

impl TryFrom<TestedRow> for TestedRule {
    type Error = TestedError;

    fn try_from(
        TestedRow {
            repo,
            folder,
            globs,
            run,
        }: TestedRow,
    ) -> Result<TestedRule, TestedError> {
        let repo: Repo = repo.parse()?;
        let run = run.filter(|run| !run.trim().is_empty());
        if run.is_none() && folder.is_none() {
            return Err(TestedError::NoRun(repo));
        }
        let globs = match (globs, &folder) {
            (Some(globs), _) => globs,
            // The project of a folder is tested at each change.
            (None, Some(_)) => vec!["**".to_owned()],
            (None, None) => return Err(TestedError::NoGlobs(repo)),
        };
        let folder = folder.map(|folder| match folder.trim_matches('/') {
            "" | "." => String::new(),
            folder => format!("{}/", folder.trim_start_matches("./")),
        });
        Ok(TestedRule {
            repo,
            folder,
            globs: Globs::new(globs)?,
            run,
        })
    }
}

impl TryFrom<Vec<TestedRow>> for Tested {
    type Error = TestedError;

    fn try_from(rows: Vec<TestedRow>) -> Result<Tested, TestedError> {
        let mut tested = Tested::default();
        for row in rows {
            match (row.repo.as_str(), &row.folder, &row.globs, &row.run) {
                ("*", None, None, None) => tested.every_test = true,
                ("*", ..) => return Err(TestedError::Every),
                _ => tested.rules.push(row.try_into()?),
            }
        }
        Ok(tested)
    }
}

/// A file whose line `key = "<commit>"` may move to another commit on fewer reviews than the file's other lines take.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedLine {
    /// The repository that holds the file.
    pub repo: Repo,
    /// The file.
    pub path: String,
    /// The line's key.
    pub key: String,
    /// The repository whose commit the line names.
    pub of: Repo,
    /// The roles of which one must approve a move of the line, in place of every other review; `[]` asks for none, and
    /// the key is never left out.
    pub requires: Group,
}

/// How each repository merges (`[gate.merge]`).
#[derive(Clone, Debug, Deserialize)]
pub struct MergeTable {
    opener: ByRepo<Account>,
    merger: ByRepo<MergedBy>,
    method: ByRepo<AskedMethod>,
    retargeter: ByRepo<Account>,
    #[serde(default)]
    tested: Tested,
    /// The tasks of a repo whose pull requests merge on their author's own approve.
    #[serde(default)]
    own_checks: BTreeMap<Repo, Vec<String>>,
    /// The lines that name a commit of another repository.
    #[serde(default)]
    pub pins: Vec<PinnedLine>,
    /// The repositories whose PR needs no review while it only moves the company to another version of `co`, as the daemon
    /// made and tried it.
    #[serde(default)]
    pub unreviewed_versions: Vec<Repo>,
    /// What merges by itself; none for nothing.
    #[serde(default, rename = "self")]
    by_itself: Option<SelfMerges>,
    #[serde(flatten)]
    rulings: Rulings,
}

impl Switches for MergeTable {
    fn switches(&self) -> Positions {
        let MergeTable {
            by_itself,
            opener: _,
            merger: _,
            method: _,
            retargeter: _,
            tested: _,
            own_checks: _,
            pins: _,
            unreviewed_versions: _,
            rulings: _,
        } = self;
        vec![("gate.merge.self".to_owned(), by_itself.is_some().into())]
    }
}

impl MergeTable {
    /// Whose account opens the repo's PRs: the owner's where a squash would make the App the author on main.
    pub fn opener_of(&self, repo: &Repo) -> Account {
        *self.opener.of(repo)
    }

    /// Who merges the repo's PRs.
    fn merger_of(&self, repo: &Repo) -> MergedBy {
        *self.merger.of(repo)
    }

    /// How the repo's PRs merge.
    pub fn method_of(&self, repo: &Repo) -> AskedMethod {
        *self.method.of(repo)
    }

    /// Whose account moves the repo's PR bases: the App's, so the PR's author runs `gh pr edit --base`, or the owner's.
    pub fn retargeter_of(&self, repo: &Repo) -> Account {
        *self.retargeter.of(repo)
    }

    /// Whether a branch may stand on another one of the repo: commits that land anew conflict with those that it holds, and its
    /// author has to move its base.
    pub fn stacks(&self, repo: &Repo) -> bool {
        self.method_of(repo) != AskedMethod::Rebase
            && self.retargeter_of(repo) == Account::App
    }

    /// Whether the author's own approve stands for the reviews each of the repo's PRs needs, in `task`.
    pub fn on_own_checks(&self, repo: &Repo, task: &str) -> bool {
        self.own_checks
            .get(repo)
            .is_some_and(|tasks| tasks.iter().any(|named| named == task))
    }

    /// Whether a PR of `repo` that only moves the company to a version which the daemon tried needs no review.
    pub fn takes_tried_versions(&self, repo: &Repo) -> bool {
        self.unreviewed_versions.contains(repo)
    }

    fn tested_rules(&self, repo: &Repo) -> impl Iterator<Item = &TestedRule> {
        let rules = self.tested.rules.iter();
        rules.filter(move |rule| rule.repo == *repo)
    }

    /// Whether some paths of the repo ask a test run of a pull request that changes them.
    pub fn asks_runs(&self, repo: &Repo) -> bool {
        self.tested_rules(repo).any(|rule| rule.run.is_some())
    }

    /// Whether a merge in the repo that no server checks asks for a run of all its tests: the row of `*` does, for each repo
    /// of which no other row speaks as a whole.
    pub fn asks_every_test(&self, repo: &Repo) -> bool {
        self.tested.every_test && !self.speaks_of_whole(repo)
    }

    /// Whether a row of the repo names no folder: it stands in place of every command that is found there.
    pub fn speaks_of_whole(&self, repo: &Repo) -> bool {
        self.tested_rules(repo).any(|rule| rule.folder.is_none())
    }

    /// Whether a row names the repo.
    pub fn names(&self, repo: &Repo) -> bool {
        self.tested_rules(repo).next().is_some()
    }

    /// Whether a row of the repo says how the project of `language` in `folder` is tested, or that it has no tests. A row
    /// speaks of the language that its command runs, and of each one there where the command tells none or stands empty.
    pub fn speaks_of(&self, repo: &Repo, folder: &str, language: TestLanguage) -> bool {
        self.tested_rules(repo)
            .filter(|rule| rule.folder.as_deref() == Some(folder))
            .any(|rule| {
                let of_row = rule.run.as_deref().and_then(TestLanguage::of);
                of_row.is_none_or(|of_row| of_row == language)
            })
    }

    /// The test runs that the rows of the repo ask for of a change of `paths`, in the table's order.
    pub fn asked_runs(&self, repo: &Repo, paths: &[&str]) -> Vec<TestedRun<'_>> {
        self.tested_rules(repo)
            .filter(|rule| paths.iter().any(|path| rule.globs.holds(path)))
            .filter_map(|rule| {
                Some(TestedRun {
                    folder: rule.folder.as_deref().unwrap_or_default(),
                    run: rule.run.as_deref()?,
                })
            })
            .collect()
    }

    /// Those of [`MergeTable::asked_runs`] that `text` does not name.
    pub fn unnamed_runs(&self, repo: &Repo, paths: &[&str], text: &str) -> Vec<String> {
        let asked = self.asked_runs(repo, paths).into_iter();
        asked
            .filter(|asked| !text.contains(asked.run))
            .map(|asked| asked.run.to_owned())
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
