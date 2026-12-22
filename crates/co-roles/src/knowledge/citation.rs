//! What a record or a playbook cites: a merged pull request, a commit, or a line of a file found by its words.

use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use thiserror::Error;

use super::{Checkouts, PrVerdicts, Verdict};

/// A path's longest length in characters.
const PATH_CHARS: usize = 200;
/// How much of a value a refusal quotes, in characters.
const QUOTED_CHARS: usize = 60;

static PR_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^https://github\.com/[\w.-]+/[\w.-]+/pull/\d+$").expect("a valid pattern"));
static REPO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.-]+/[\w.-]+$").expect("a valid pattern"));
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{7,40}$").expect("a valid pattern"));
/// Record text reaches every agent's context, so it may not carry line breaks or other controls that would let it
/// pose as the printout's own headings.
pub(crate) static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\x00-\x1f\x7f]").expect("a valid pattern"));

/// Why a record's citation, or a playbook's quote, cannot be one.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(crate) enum CitationError {
    /// A citation without the field its kind needs.
    #[error("{kind} citation has no {field}")]
    Missing {
        /// The citation's kind.
        kind: &'static str,
        /// The field it lacks.
        field: &'static str,
    },
    /// A `pr` citation whose link is no full pull request link.
    #[error("pr {0:?} is not a full pull request link")]
    PrLink(String),
    /// A `commit` citation whose sha is no hex sha.
    #[error("commit {0:?} is not a hex sha")]
    Sha(String),
    /// A citation with no kind, by its number in the record, from 1.
    #[error("citation {0} has no kind")]
    NoKind(usize),
    /// A file citation without these parts.
    #[error("file citation lacks {}", .0.join(", "))]
    Lacks(Vec<&'static str>),
    /// A path or quote holding a control character, by the path's first characters.
    #[error("path or quote of {0:?} holds a control character")]
    Control(String),
    /// A path outside the repository, or too long, by its first characters.
    #[error("path {0:?} is not a relative path inside the repo of at most {PATH_CHARS} chars")]
    Path(String),
    /// A line below 1.
    #[error("line {0} is not a positive integer")]
    Line(i64),
    /// A repository named other than `owner/repo`.
    #[error("repo {0:?} is not owner/repo")]
    Repo(String),
}

/// What a record cites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Citation {
    /// A pull request, by its full link, which must have merged.
    Pr(String),
    /// A commit, which must be on the checked branch.
    Commit {
        /// Its repository, `owner/repo` lowercased.
        repo: String,
        /// Its sha, 7 to 40 hex digits.
        commit: String,
    },
    /// A line of a file.
    File(Quote),
    /// A kind a newer format adds: kept, and reported as unchecked.
    Other(String),
}

/// A line of a repository's file, found again by the words quoted from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    /// The repository, `owner/repo` lowercased.
    pub repo: String,
    /// The file, relative to the repository's root.
    pub path: String,
    /// The line the quote stood on when it was cited, from 1.
    pub line: usize,
    /// The words of the line.
    pub quote: String,
}

/// A citation as a record file holds it; a kind's own fields beside these are a newer format's, and ignored.
#[derive(Debug, Deserialize)]
pub(crate) struct RawCitation {
    kind: Option<String>,
    pr: Option<String>,
    repo: Option<String>,
    path: Option<String>,
    line: Option<i64>,
    quote: Option<String>,
    commit: Option<String>,
}

impl Citation {
    /// What re-reading it found: a PR from GitHub when online, a file line or commit in its repository's checkout.
    pub(crate) fn verdict(&self, checkouts: &Checkouts, online: Option<&PrVerdicts>) -> Verdict {
        match self {
            Citation::Pr(link) => online.map_or_else(|| Verdict::Unverified("offline".to_owned()), |prs| prs.of(link)),
            Citation::Commit { repo, commit } => checkouts.get(repo).map_or_else(
                || Verdict::Unverified(format!("no checkout of {repo}")),
                |c| c.has(commit),
            ),
            Citation::File(quote) => checkouts.get(&quote.repo).map_or_else(
                || Verdict::Unverified(format!("no checkout of {}", quote.repo)),
                |c| c.find(quote),
            ),
            Citation::Other(kind) => Verdict::Unverified(format!("this checker does not check {kind} citations")),
        }
    }

    /// The `n`th citation of a record (from 1), or why it cannot be one.
    pub(crate) fn of(raw: RawCitation, n: usize) -> Result<Citation, CitationError> {
        match raw.kind.as_deref() {
            Some("pr") => {
                let pr = raw.pr.ok_or(CitationError::Missing {
                    kind: "pr",
                    field: "link",
                })?;
                match PR_LINK.is_match(&pr) {
                    true => Ok(Citation::Pr(pr)),
                    false => Err(CitationError::PrLink(pr)),
                }
            }
            Some("commit") => {
                let missing = |field| CitationError::Missing { kind: "commit", field };
                let commit = raw.commit.ok_or(missing("sha"))?;
                if !SHA.is_match(&commit) {
                    return Err(CitationError::Sha(commit));
                }
                let name = raw.repo.ok_or(missing("repo"))?;
                Ok(Citation::Commit {
                    repo: repo(&name)?,
                    commit,
                })
            }
            Some("file") => Ok(Citation::File(Quote::new(
                raw.repo.as_deref(),
                raw.path.unwrap_or_default(),
                raw.line.unwrap_or(0),
                raw.quote.unwrap_or_default(),
            )?)),
            Some(kind) if !kind.is_empty() => Ok(Citation::Other(kind.to_owned())),
            _ => Err(CitationError::NoKind(n)),
        }
    }
}

impl Quote {
    /// A quote of `path`'s line `line` in `repo`, or why it cannot be one: each part given, no control character, a
    /// relative path inside the repository, a positive line.
    pub(crate) fn new(repo_name: Option<&str>, path: String, line: i64, quote: String) -> Result<Quote, CitationError> {
        let missing: Vec<&str> = [
            ("repo", repo_name.is_none_or(str::is_empty)),
            ("path", path.is_empty()),
            ("line", line == 0),
            ("quote", quote.is_empty()),
        ]
        .into_iter()
        .filter_map(|(name, lacks)| lacks.then_some(name))
        .collect();
        if !missing.is_empty() {
            return Err(CitationError::Lacks(missing));
        }
        let head: String = path.chars().take(QUOTED_CHARS).collect();
        if CONTROL.is_match(&path) || CONTROL.is_match(&quote) {
            return Err(CitationError::Control(head));
        }
        if path.chars().count() > PATH_CHARS || path.starts_with('/') || path.split('/').any(|part| part == "..") {
            return Err(CitationError::Path(head));
        }
        let Ok(line) = usize::try_from(line) else {
            return Err(CitationError::Line(line));
        };
        Ok(Quote {
            repo: repo(repo_name.unwrap_or_default())?,
            path,
            line,
            quote,
        })
    }
}

/// `name` lowercased when it is `owner/repo`.
fn repo(name: &str) -> Result<String, CitationError> {
    match REPO.is_match(name) {
        true => Ok(name.to_lowercase()),
        false => Err(CitationError::Repo(name.to_owned())),
    }
}
