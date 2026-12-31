//! Whose merge a change is, the company's, a manager's or the owner's: approvals.toml's `[gate.merge.never]`, `routine`,
//! `marked`, `asked` and `reasons`.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    sync::Arc,
};

use regex::Regex;
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use thiserror::Error;

use super::{
    MergeTable,
    MergedBy,
};
use crate::{
    MANAGER,
    company::OWNER,
    config::{
        ConfigError,
        PathRule,
        Routing,
    },
    globs::Paths,
    subject::Repo,
};

/// One file a pull request changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed<'f> {
    /// Its path.
    pub path: &'f str,
    /// The old path of a rename.
    pub previous: Option<&'f str>,
    /// Each added or removed line, without its sign; none where GitHub does not show every one.
    pub lines: Option<Vec<&'f str>>,
}

impl<'f> Changed<'f> {
    /// The file at `path`, of which nothing more is known.
    pub fn at(path: &'f str) -> Changed<'f> {
        Changed {
            path,
            previous: None,
            lines: None,
        }
    }
}

impl Changed<'_> {
    /// Its path, and its old path where it was renamed.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path).chain(self.previous)
    }

    /// Whether `path` says what the repo's CI runs or who reviews its changes.
    fn guards(path: &str) -> bool {
        path.starts_with(".github/") || path.rsplit('/').next() == Some("CODEOWNERS")
    }

    /// Every line it changes, where all are known: a rename may bring in more than its patch shows.
    fn shown(&self) -> Option<&[&str]> {
        self.lines.as_deref().filter(|_| self.previous.is_none())
    }
}

/// Whose merge a change is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ruling {
    /// The company's.
    Company,
    /// A manager's, who judges whether it needs the owner.
    Manager(LeftToManager),
    /// The owner's, for this.
    Owner(Critical),
}

impl Ruling {
    /// Whether nobody merges it without the owner's own word.
    pub fn is_owners(&self) -> bool {
        match self {
            Ruling::Owner(_) => true,
            Ruling::Company | Ruling::Manager(_) => false,
        }
    }
}

/// What makes a change a manager's to judge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftToManager {
    /// The first path of it that no row leaves to the company.
    pub path: String,
    /// What `[[gate.merge.reasons]]` says of the path.
    pub reason: Option<String>,
}

impl fmt::Display for LeftToManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LeftToManager { path, reason } = self;
        let reason = reason
            .as_ref()
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        write!(
            f,
            "{path}: no row of [gate.merge.routine] names it, and a {MANAGER} judges whether it needs {OWNER}{reason}"
        )
    }
}

/// What makes a change the owner's to merge.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Critical {
    /// Nothing tells what it changes.
    #[error("GitHub does not list every file it changes")]
    Unlisted,
    /// `[gate.merge]` holds a key none of its rules has, such as a misspelt `never`.
    #[error("[gate.merge] has a key {0:?} that `co` does not know")]
    UnknownKey(String),
    /// A row of `[[gate.merge.asked]]` names an importance whose paths are not known.
    #[error("[[gate.merge.asked]] names the importance {0:?}, whose paths are not known")]
    UnknownImportance(String),
    /// A task that links it asks the owner about each of its merges, by its id.
    #[error("{0} asks {OWNER} about each merge (co task merges)")]
    Task(String),
    /// A manager handed it to the owner, for this reason.
    #[error("a {MANAGER} asks {OWNER} about it (co pr hand-up): {0}")]
    Handed(String),
    /// A path of it.
    #[error("{path}: {why}{}", .reason.as_ref().map(|reason| format!(" ({reason})")).unwrap_or_default())]
    Path {
        /// The path.
        path: String,
        /// The rule that holds it.
        why: HeldBy,
        /// What `[[gate.merge.reasons]]` says of the path.
        reason: Option<String>,
    },
}

/// The rule that leaves a path to the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeldBy {
    /// `[gate.merge.never]` names it.
    Never,
    /// The company does not merge in the repo, and `[gate.merge.routine]` does not name it.
    Unnamed,
    /// It says what CI runs or who reviews, and neither `[gate.merge.never]` nor `[[gate.merge.asked]]` names it.
    Guard,
    /// A changed line holds what a row of `[[gate.merge.marked]]` looks for, or not every line is known.
    Marked,
    /// A row of `[[gate.merge.asked]]` holds it until a reviewer's approve at the head carries a check.
    Asked {
        /// The reviewer's role.
        role: String,
        /// The check.
        check: String,
    },
    /// It changes a line its row of `[[gate.merge.asked]]` does not allow, or not every line is known.
    Lines,
}

impl fmt::Display for HeldBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeldBy::Never => f.write_str("[gate.merge.never] names it"),
            HeldBy::Unnamed => f.write_str("no row of [gate.merge.routine] names it"),
            HeldBy::Guard => f.write_str(
                "it says what CI runs or who reviews, and no row of [[gate.merge.asked]] says who may let it go",
            ),
            HeldBy::Marked => f.write_str(
                "a changed line holds what [[gate.merge.marked]] looks for, or GitHub does not show them all",
            ),
            HeldBy::Asked { role, check } => {
                write!(
                    f,
                    "it is {OWNER}'s until a {role}'s approve at this head carries `--checks {check}`"
                )
            }
            HeldBy::Lines => f.write_str(
                "it changes more than the lines [[gate.merge.asked]] allows, or GitHub does not show them all",
            ),
        }
    }
}

/// What a line holds.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
struct Part(Arc<Regex>);

/// What a line is, from its start to its end.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
struct Whole(Arc<Regex>);

/// A pattern that does not read, or that says nothing.
#[derive(Debug, Error)]
enum PatternError {
    /// Every line would hold it.
    #[error("an empty pattern matches every line")]
    Empty,
    /// It is no regular expression.
    #[error(transparent)]
    Regex(#[from] regex::Error),
}

impl TryFrom<String> for Part {
    type Error = PatternError;

    fn try_from(text: String) -> Result<Part, PatternError> {
        match text.as_str() {
            "" => Err(PatternError::Empty),
            text => Ok(Part(Arc::new(Regex::new(text)?))),
        }
    }
}

impl TryFrom<String> for Whole {
    type Error = PatternError;

    fn try_from(text: String) -> Result<Whole, PatternError> {
        // Read alone first: `a)|(b` would close the group that anchors it.
        Regex::new(&text)?;
        Ok(Whole(Arc::new(Regex::new(&format!(r"\A(?:{text})\z"))?)))
    }
}

/// Paths where the owner merges a change with a line that holds `line`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MarkedRow {
    repos: Vec<Repo>,
    globs: Paths,
    line: Part,
}

/// The paths a row of `asked` names.
#[derive(Clone, Debug)]
enum Named {
    /// Those its `globs` hold.
    Globs(Paths),
    /// Those routing.toml's `rules` give its `importance`; no rule before the table is read beside routing.toml.
    Importance {
        importance: String,
        rules: Vec<PathRule>,
    },
}

/// A row that names its paths in no way, or in two.
#[derive(Debug, Error)]
#[error("a row of [[gate.merge.asked]] has `globs` or `importance`, one of the two")]
struct NamedError;

/// A row of `asked` as the file has it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskedFile {
    repos: Vec<Repo>,
    globs: Option<Paths>,
    importance: Option<String>,
    role: String,
    check: String,
    lines: Option<Whole>,
}

/// Paths the company merges once an approve of `role` at the head carries `check`; with `lines`, only a change of
/// whole lines it matches.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "AskedFile")]
struct AskedRow {
    repos: Vec<Repo>,
    named: Named,
    role: String,
    check: String,
    lines: Option<Whole>,
}

impl TryFrom<AskedFile> for AskedRow {
    type Error = NamedError;

    fn try_from(row: AskedFile) -> Result<AskedRow, NamedError> {
        let named = match (row.globs, row.importance) {
            (Some(globs), None) => Named::Globs(globs),
            (None, Some(importance)) => Named::Importance {
                importance,
                rules: Vec::new(),
            },
            (Some(_), Some(_)) | (None, None) => return Err(NamedError),
        };
        Ok(AskedRow {
            repos: row.repos,
            named,
            role: row.role,
            check: row.check,
            lines: row.lines,
        })
    }
}

impl AskedRow {
    /// Whether it names `path` of `repo`.
    fn names(&self, repo: &Repo, path: &str) -> bool {
        self.repos.contains(repo)
            && match &self.named {
                Named::Globs(globs) => globs.hold(path),
                Named::Importance { rules, .. } => {
                    rules.iter().any(|rule| rule.matches(repo.as_str(), path))
                }
            }
    }

    /// What still leaves `file` to the owner, when `said` tells whether an approve of a role at the head carries a
    /// check.
    fn holds(
        &self,
        file: &Changed<'_>,
        said: &impl Fn(&str, &str) -> bool,
    ) -> Option<HeldBy> {
        if let Some(allowed) = &self.lines
            && !file
                .shown()
                .is_some_and(|lines| lines.iter().all(|line| allowed.0.is_match(line)))
        {
            return Some(HeldBy::Lines);
        }
        (!said(&self.role, &self.check)).then(|| HeldBy::Asked {
            role: self.role.clone(),
            check: self.check.clone(),
        })
    }
}

/// Why the owner decides on some paths, in words.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonRow {
    repos: Vec<Repo>,
    globs: Paths,
    why: String,
}

/// The paths of each repo the owner merges, or leaves to the company.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rulings {
    never: BTreeMap<Repo, Paths>,
    routine: BTreeMap<Repo, Paths>,
    marked: Vec<MarkedRow>,
    asked: Vec<AskedRow>,
    reasons: Vec<ReasonRow>,
    /// Every key of `[gate.merge]` that no field takes.
    #[serde(flatten)]
    others: BTreeMap<String, IgnoredAny>,
}

impl MergeTable {
    /// Gives each row of `asked` that names an importance the paths `routing` gives it, and `[gate.merge.self]` those of
    /// its own. An error where it gives a row none in one of its repos, or does not know an importance.
    pub(crate) fn route(&mut self, routing: &Routing) -> Result<(), ConfigError> {
        for row in &mut self.rulings.asked {
            let Named::Importance { importance, rules } = &mut row.named else {
                continue;
            };
            let paths = routing.paths.iter();
            *rules = paths
                .filter(|rule| rule.importance == *importance)
                .cloned()
                .collect();
            let pathless =
                |repo: &&Repo| !rules.iter().any(|rule| rule.covers(repo.as_str()));
            let mut without = row.repos.iter().filter(pathless).peekable();
            if without.peek().is_some() {
                return Err(ConfigError::Unknown {
                    what: "path rule for the [[gate.merge.asked]] importance",
                    named: without
                        .map(|repo| format!("{importance} in {repo}"))
                        .collect(),
                    known: routing.paths.iter().map(PathRule::to_string).collect(),
                });
            }
        }
        self.route_by_itself(routing)
    }

    /// Whose merge a change of `files` in `repo` is, when `said` tells whether an approve of a role at its head carries
    /// a check. `never` wins over every other row, and a path two rows hold is the owner's until both let it go. What CI
    /// runs and who reviews is the owner's where no row says otherwise, and so is every change while the table has a key
    /// `co` does not know. One path of the owner's makes the whole change theirs, whatever a manager may judge beside it.
    pub fn ruling(
        &self,
        repo: &Repo,
        files: &[Changed<'_>],
        said: impl Fn(&str, &str) -> bool,
    ) -> Ruling {
        if let Some(key) = self.rulings.others.keys().next() {
            return Ruling::Owner(Critical::UnknownKey(key.clone()));
        }
        let unread = self.rulings.asked.iter().find_map(|row| match &row.named {
            Named::Importance { importance, rules } if rules.is_empty() => {
                Some(importance)
            }
            _ => None,
        });
        if let Some(importance) = unread {
            return Ruling::Owner(Critical::UnknownImportance(importance.clone()));
        }
        if files.is_empty() {
            return Ruling::Owner(Critical::Unlisted);
        }
        let reason = |path: &str| {
            let mut reasons = self.rulings.reasons.iter();
            reasons
                .find(|row| row.repos.contains(repo) && row.globs.hold(path))
                .map(|row| row.why.clone())
        };
        let mut judged = None;
        let changed = files
            .iter()
            .flat_map(|file| file.paths().map(move |path| (file, path)));
        for (file, path) in changed {
            let Some(why) = self.held(repo, file, path, &said) else {
                continue;
            };
            if why != HeldBy::Unnamed || self.merger_of(repo) != MergedBy::Manager {
                return Ruling::Owner(Critical::Path {
                    path: path.to_owned(),
                    why,
                    reason: reason(path),
                });
            }
            judged.get_or_insert_with(|| LeftToManager {
                path: path.to_owned(),
                reason: reason(path),
            });
        }
        judged.map_or(Ruling::Company, Ruling::Manager)
    }

    /// The role and the check of each approve that the company's merge of `path` waits for, but of a row that names `lines`.
    pub fn asks(&self, repo: &Repo, path: &str) -> impl Iterator<Item = (&str, &str)> {
        let never = self
            .rulings
            .never
            .get(repo)
            .is_some_and(|never| never.hold(path));
        let rows = self.rulings.asked.iter();
        rows.filter(move |row| !never && row.lines.is_none() && row.names(repo, path))
            .map(|row| (row.role.as_str(), row.check.as_str()))
    }

    /// Whether an approve may let go of `path`, by any row of `asked`.
    pub fn is_asked(&self, repo: &Repo, path: &str) -> bool {
        let mut rows = self.rulings.asked.iter();
        rows.any(|row| row.names(repo, path))
    }

    /// The roles whose approve `files` still wait for, when `said` tells whether an approve of a role at the head carries a
    /// check. Of a row that names `lines`, where each changed line is one of those. What else holds a file is not looked at.
    pub fn awaited(
        &self,
        repo: &Repo,
        files: &[Changed<'_>],
        said: impl Fn(&str, &str) -> bool,
    ) -> BTreeSet<String> {
        let mut roles = BTreeSet::new();
        for file in files {
            for path in file.paths() {
                let rows = self.rulings.asked.iter();
                let named = rows.filter(|row| row.names(repo, path));
                roles.extend(named.filter_map(|row| match row.holds(file, &said) {
                    Some(HeldBy::Asked { role, .. }) => Some(role),
                    _ => None,
                }));
            }
        }
        roles
    }

    /// The checks that the merge of a change of `files` asks an approve of `role` for, each with the files that ask for it.
    pub fn asked_of<'f>(
        &self,
        repo: &Repo,
        role: &str,
        files: &'f [String],
    ) -> BTreeMap<&str, Vec<&'f str>> {
        let mut checks: BTreeMap<&str, Vec<&'f str>> = BTreeMap::new();
        for path in files {
            for (_, check) in self.asks(repo, path).filter(|(asked, _)| *asked == role) {
                let paths = checks.entry(check).or_default();
                if !paths.contains(&path.as_str()) {
                    paths.push(path);
                }
            }
        }
        checks
    }

    /// The rule that keeps `path` of `file` from the company's merge; none where the company merges it.
    fn held(
        &self,
        repo: &Repo,
        file: &Changed<'_>,
        path: &str,
        said: &impl Fn(&str, &str) -> bool,
    ) -> Option<HeldBy> {
        let Rulings {
            never,
            routine,
            marked,
            asked,
            ..
        } = &self.rulings;
        let named = |rows: &BTreeMap<Repo, Paths>| {
            rows.get(repo).is_some_and(|paths| paths.hold(path))
        };
        if named(never) {
            return Some(HeldBy::Never);
        }
        let mut marks = marked
            .iter()
            .filter(|row| row.repos.contains(repo) && row.globs.hold(path));
        if marks.any(|row| {
            file.shown()
                .is_none_or(|lines| lines.iter().any(|line| row.line.0.is_match(line)))
        }) {
            return Some(HeldBy::Marked);
        }
        let mut asks = asked.iter().filter(|row| row.names(repo, path)).peekable();
        if asks.peek().is_some() {
            return asks.find_map(|row| row.holds(file, said));
        }
        if Changed::guards(path) {
            return Some(HeldBy::Guard);
        }
        (self.merger_of(repo) != MergedBy::Company && !named(routine))
            .then_some(HeldBy::Unnamed)
    }
}
