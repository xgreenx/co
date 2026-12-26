//! Whose merge a change is, the company's or the owner's: approvals.toml's `[gate.merge.never]`, `routine`, `marked`,
//! `asked` and `reasons`.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use regex::Regex;
use serde::Deserialize;
use serde::de::IgnoredAny;
use thiserror::Error;

use super::{MergeTable, MergedBy};
use crate::company::OWNER;
use crate::config::{ConfigError, PathRule, Routing};
use crate::globs::Paths;
use crate::subject::Repo;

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
    /// The owner's, for this.
    Owner(Critical),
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
    /// The owner merges in the repo, and `[gate.merge.routine]` does not name it.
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
    Importance { importance: String, rules: Vec<PathRule> },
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
                Named::Importance { rules, .. } => rules.iter().any(|rule| rule.matches(repo.as_str(), path)),
            }
    }

    /// What still leaves `file` to the owner, when `said` tells whether an approve of a role at the head carries a
    /// check.
    fn holds(&self, file: &Changed<'_>, said: &impl Fn(&str, &str) -> bool) -> Option<HeldBy> {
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

/// The table of `[gate.merge]` that a person reads and `co` does not.
const BY_HAND: &str = "admin_code";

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
            *rules = paths.filter(|rule| rule.importance == *importance).cloned().collect();
            let pathless = |repo: &&Repo| !rules.iter().any(|rule| rule.covers(repo.as_str()));
            let mut without = row.repos.iter().filter(pathless).peekable();
            if without.peek().is_some() {
                return Err(ConfigError::Unknown {
                    what: "path rule for the [[gate.merge.asked]] importance",
                    named: without.map(|repo| format!("{importance} in {repo}")).collect(),
                    known: routing.paths.iter().map(PathRule::to_string).collect(),
                });
            }
        }
        self.route_by_itself(routing)
    }

    /// Whose merge a change of `files` in `repo` is, when `said` tells whether an approve of a role at its head carries
    /// a check. `never` wins over every other row, and a path two rows hold is the owner's until both let it go. What CI
    /// runs and who reviews is the owner's where no row says otherwise, and so is every change while the table has a key
    /// `co` does not know.
    pub fn ruling(&self, repo: &Repo, files: &[Changed<'_>], said: impl Fn(&str, &str) -> bool) -> Ruling {
        if let Some(key) = self.rulings.others.keys().find(|key| *key != BY_HAND) {
            return Ruling::Owner(Critical::UnknownKey(key.clone()));
        }
        let unread = self.rulings.asked.iter().find_map(|row| match &row.named {
            Named::Importance { importance, rules } if rules.is_empty() => Some(importance),
            _ => None,
        });
        if let Some(importance) = unread {
            return Ruling::Owner(Critical::UnknownImportance(importance.clone()));
        }
        if files.is_empty() {
            return Ruling::Owner(Critical::Unlisted);
        }
        let held = files
            .iter()
            .flat_map(|file| file.paths().map(move |path| (file, path)))
            .find_map(|(file, path)| Some((path, self.held(repo, file, path, &said)?)));
        let Some((path, why)) = held else {
            return Ruling::Company;
        };
        let mut reasons = self.rulings.reasons.iter();
        Ruling::Owner(Critical::Path {
            path: path.to_owned(),
            why,
            reason: reasons
                .find(|row| row.repos.contains(repo) && row.globs.hold(path))
                .map(|row| row.why.clone()),
        })
    }

    /// The checks that an approve of `role` still has to carry for the company to merge a change of `paths` in `repo`, each
    /// with the paths that ask for it, where it carries `said`. A path that is the owner's whatever a reviewer says asks for
    /// none, and so does a row that names `lines`, since the paths alone do not tell whether it holds.
    pub fn unsaid<'t>(
        &'t self,
        repo: &Repo,
        paths: &'t [String],
        role: &str,
        said: &[String],
    ) -> BTreeMap<&'t str, Vec<&'t str>> {
        let never = self.rulings.never.get(repo);
        let mut unsaid: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for row in &self.rulings.asked {
            if row.role != role || row.lines.is_some() || said.contains(&row.check) {
                continue;
            }
            let held = paths.iter().filter(|path| row.names(repo, path));
            for path in held.filter(|path| never.is_none_or(|never| !never.hold(path))) {
                let paths = unsaid.entry(&row.check).or_default();
                if !paths.contains(&path.as_str()) {
                    paths.push(path);
                }
            }
        }
        unsaid
    }

    /// The rule that leaves `path` of `file` to the owner; none where the company merges it.
    fn held(&self, repo: &Repo, file: &Changed<'_>, path: &str, said: &impl Fn(&str, &str) -> bool) -> Option<HeldBy> {
        let Rulings {
            never,
            routine,
            marked,
            asked,
            ..
        } = &self.rulings;
        let named = |rows: &BTreeMap<Repo, Paths>| rows.get(repo).is_some_and(|paths| paths.hold(path));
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
        (self.merger_of(repo) == MergedBy::Owner && !named(routine)).then_some(HeldBy::Unnamed)
    }
}
