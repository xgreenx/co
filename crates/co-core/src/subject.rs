//! What a verdict judges: a PR, a release, a push, or the task's route.

use std::fmt;
use std::iter;
use std::str::FromStr;
use std::sync::LazyLock;
use std::time::Duration;

use percent_encoding::percent_decode_str;
use regex::Regex;

use crate::company::{BOARD_ACCOUNTS, OWNER_LOGIN};
use crate::pattern;
use crate::process::{Command, CommandRunner, Env};
use crate::refusal::{Refusal, Refuses};
use crate::text::Fold;

static PR_URL: LazyLock<Regex> = pattern!(r"^https://github\.com/([\w.-]+/[\w.-]+)/pull/(\d+)$");
/// A PR's link anywhere in a text.
static PR_LINK: LazyLock<Regex> = pattern!(r"https://github\.com/[\w.-]+/[\w.-]+/pull/\d+");
/// A workflow run's link, that of one of its attempts or jobs too.
static RUN_URL: LazyLock<Regex> =
    pattern!(r"^https://github\.com/([\w.-]+/[\w.-]+)/actions/runs/(\d+)(?:/(?:attempts|job)/\d+)*$");
static RELEASE: LazyLock<Regex> = pattern!(r"^release:([\w.-]+/[\w.-]+)@(\S+)$");
/// The page of a release on GitHub.
static RELEASE_PAGE: LazyLock<Regex> = pattern!(r"^https://github\.com/([\w.-]+/[\w.-]+)/releases/tag/([^\s?#]+)$");
/// How the page of a draft names it in the place of a tag.
const DRAFT: &str = "untagged-";
static PUSH: LazyLock<Regex> = pattern!(r"^push:([\w.-]+/[\w.-]+)@(\S+)$");
static REPO: LazyLock<Regex> = pattern!(r"^[\w.-]+/[\w.-]+$");
/// A git remote's address of a repository on GitHub, in each form git takes.
static REMOTE: LazyLock<Regex> = pattern!(
    r"^(?i:(?:https?|git)://(?:[^/?#@]*@)?github\.com/|ssh://(?:[^/?#@]*@)?github\.com(?::22)?/|(?:[^/:@]*@)?github\.com:)([\w.-]+/[\w.-]+?)(?:\.git)?/?$"
);

/// Branches a reviewed push never lands on; the repository's own default branch is refused at the push.
const UNPUSHED_BRANCHES: [&str; 3] = ["main", "master", "tasks"];
/// git push resolves a destination without refs/ against the remote's refs, so heads/main lands on refs/heads/main.
const REF_PREFIXES: [&str; 4] = ["refs/", "heads/", "tags/", "remotes/"];
/// How long git has to judge a branch name.
const GIT_DEADLINE: Duration = Duration::from_secs(10);

/// A GitHub repository, `owner/name`. GitHub matches it without case, so the company keeps it lowercase.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Repo {
    text: String,
    /// Where its `/` stands.
    slash: usize,
}

/// A text that is not `owner/name`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not a repo: {0:?}; name it as <owner>/<repo>, with no host or .git")]
pub struct RepoError(String);

impl Refuses for RepoError {}

impl Repo {
    /// The repository a git remote's `url` names; none on another host, or for a folder.
    pub fn of_remote(url: &str) -> Option<Repo> {
        REMOTE.captures(url.trim())?[1].parse().ok()
    }

    /// `owner/name`, lowercase.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The account it belongs to.
    pub fn owner(&self) -> &str {
        &self.text[..self.slash]
    }

    /// Whether the company's owner or one of its accounts holds it.
    pub fn ours(&self) -> bool {
        iter::once(&*OWNER_LOGIN)
            .chain(BOARD_ACCOUNTS.iter().copied())
            .any(|account| self.owner().eq_ignore_ascii_case(account))
    }

    /// Its name, without the owner.
    pub fn name(&self) -> &str {
        &self.text[self.slash + 1..]
    }

    /// Whether `text` names it whole, as `owner/name` or in a link: `owner/name-x` and `x-owner/name` are others.
    pub fn named_in(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
        text.match_indices(self.as_str()).any(|(at, name)| {
            let mut after = text[at + name.len()..].chars();
            let longer = match after.next() {
                Some('.') => after.next().is_some_and(part) && !text[at + name.len()..].starts_with(".git"),
                next => next.is_some_and(part),
            };
            !longer && !text[..at].ends_with(|c| part(c) || c == '.')
        })
    }
}

crate::as_text!(Repo);

impl FromStr for Repo {
    type Err = RepoError;

    /// Refuses any other spelling of a repo: a host, a URL, an scp address, a `.git` suffix or gh's `{owner}/{repo}`
    /// placeholders, each of which gh or GitHub may read as some repo, and `.` or `..`
    /// as a part, which leaves a folder.
    fn from_str(text: &str) -> Result<Repo, RepoError> {
        let name = text.to_lowercase();
        let named =
            REPO.is_match(text) && !name.ends_with(".git") && !name.split('/').any(|part| part == "." || part == "..");
        match name.find('/') {
            Some(slash) if named => Ok(Repo { text: name, slash }),
            _ => Err(RepoError(text.to_owned())),
        }
    }
}

impl fmt::Display for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A text that names no subject.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SubjectError {
    /// It is no PR's link, where only a PR is taken.
    #[error("not a PR link: {0:?}; use https://github.com/<owner>/<repo>/pull/<n>")]
    PullRequest(String),
    /// It is no workflow run's link, where only a run is taken.
    #[error("not a run's link: {0:?}; use https://github.com/<owner>/<repo>/actions/runs/<id>")]
    Run(String),
    /// It is no release, where only a release is taken.
    #[error(
        "not a release: {0:?}; use https://github.com/<owner>/<repo>/releases/tag/<tag> or release:<owner>/<repo>@<tag>"
    )]
    Release(String),
    /// It is nothing a verdict judges.
    #[error(
        "not a PR link, a release, a push or a route: {0:?}; use https://github.com/<owner>/<repo>/pull/<n>, \
         release:<owner>/<repo>@<tag>, push:<owner>/<repo>@<branch> or route"
    )]
    Subject(String),
}

impl Refuses for SubjectError {}

/// A pull request. On the wire it is its link, `https://github.com/<owner>/<repo>/pull/<n>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PullRequestRef {
    /// Its repository.
    pub repo: Repo,
    /// Its number.
    pub number: u64,
}

impl PullRequestRef {
    /// Each pull request `text` links, in its order.
    pub fn linked(text: &str) -> impl Iterator<Item = PullRequestRef> {
        PR_LINK.find_iter(text).filter_map(|link| link.as_str().parse().ok())
    }

    /// The one pull request `text` links; none when it links none, or more than one.
    pub fn sole_link(text: &str) -> Option<PullRequestRef> {
        let mut linked = PullRequestRef::linked(text);
        let first = linked.next()?;
        linked.all(|other| other == first).then_some(first)
    }
}

impl FromStr for PullRequestRef {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || SubjectError::PullRequest(text.to_owned());
        let found = PR_URL.captures(text).ok_or_else(error)?;
        Ok(PullRequestRef {
            repo: found[1].parse().map_err(|_| error())?,
            number: found[2].parse().map_err(|_| error())?,
        })
    }
}

crate::as_text!(PullRequestRef);

impl fmt::Display for PullRequestRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://github.com/{}/pull/{}", self.repo, self.number)
    }
}

/// A run of a GitHub workflow. On the wire it is its link, `https://github.com/<owner>/<repo>/actions/runs/<id>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RunRef {
    /// Its repository.
    pub repo: Repo,
    /// GitHub's id of it, the same at every attempt.
    pub id: u64,
}

impl FromStr for RunRef {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = || SubjectError::Run(text.to_owned());
        let found = RUN_URL.captures(text).ok_or_else(error)?;
        Ok(RunRef {
            repo: found[1].parse().map_err(|_| error())?,
            id: found[2].parse().map_err(|_| error())?,
        })
    }
}

crate::as_text!(RunRef);

impl fmt::Display for RunRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://github.com/{}/actions/runs/{}", self.repo, self.id)
    }
}

/// A release, by its tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ReleaseRef {
    /// Its repository.
    pub repo: Repo,
    /// The tag.
    pub tag: String,
}

crate::as_text!(ReleaseRef);

impl ReleaseRef {
    /// The repository of the draft whose page `link` is. That page gets another address once the release is out.
    pub fn draft_of(link: &str) -> Option<Repo> {
        let page = RELEASE_PAGE.captures(link).filter(|page| page[2].starts_with(DRAFT))?;
        page[1].parse().ok()
    }
}

/// `release:owner/name@tag`, or the link of its page on GitHub, whose tag a browser writes with some signs as `%2F`. The
/// page of a draft names none.
impl FromStr for ReleaseRef {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<ReleaseRef, SubjectError> {
        let error = || SubjectError::Release(text.to_owned());
        let named = match RELEASE_PAGE.captures(text) {
            Some(_) if ReleaseRef::draft_of(text).is_some() => return Err(error()),
            Some(page) => {
                let tag = percent_decode_str(&page[2]).decode_utf8().map_err(|_| error())?;
                format!("release:{}@{tag}", &page[1])
            }
            None => text.to_owned(),
        };
        let found = RELEASE.captures(&named).ok_or_else(error)?;
        Ok(ReleaseRef {
            repo: found[1].parse().map_err(|_| error())?,
            tag: found[2].to_owned(),
        })
    }
}

impl fmt::Display for ReleaseRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "release:{}@{}", self.repo, self.tag)
    }
}

/// A commit GitHub may not hold yet, judged before it is pushed to `branch` of `repo`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PushRef {
    /// Its repository.
    pub repo: Repo,
    /// The branch it lands on.
    pub branch: String,
}

impl PushRef {
    /// Why no push may be judged for this branch: a name git refuses as a branch, or one no reviewed push lands on.
    pub fn refusal(&self, runner: &impl CommandRunner) -> Result<(), Refusal> {
        let folded = self.branch.fold();
        if UNPUSHED_BRANCHES.contains(&folded.as_str()) || REF_PREFIXES.iter().any(|p| folded.starts_with(p)) {
            return Err(Refusal::new(format!(
                "a reviewed push never lands on {}; name the PR's own branch.",
                self.branch
            )));
        }
        let argv = ["git", "check-ref-format", "--branch", self.branch.as_str()].map(String::from);
        let checked = runner.run(&Command::new(argv, GIT_DEADLINE).env(Env::current().real()));
        let accepted = checked
            .is_ok_and(|done| done.succeeded() && String::from_utf8_lossy(&done.stdout).trim() == self.branch.as_str());
        if accepted {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "{:?} is not a branch name git accepts (git check-ref-format --branch).",
            self.branch
        )))
    }
}

impl fmt::Display for PushRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "push:{}@{}", self.repo, self.branch)
    }
}

/// A verdict's subject. On the wire it is its text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Subject {
    /// A PR, by its link.
    PullRequest(PullRequestRef),
    /// A release, `release:<owner/repo>@<tag>`.
    Release(ReleaseRef),
    /// A push, `push:<owner/repo>@<branch>`.
    Push(PushRef),
    /// The task's route, `route`.
    Route,
}

impl Subject {
    const ROUTE: &str = "route";

    /// The repository it is in; none for the route.
    pub fn repo(&self) -> Option<&Repo> {
        match self {
            Subject::PullRequest(PullRequestRef { repo, .. })
            | Subject::Release(ReleaseRef { repo, .. })
            | Subject::Push(PushRef { repo, .. }) => Some(repo),
            Subject::Route => None,
        }
    }

    /// The pull request it is; none for any other.
    pub fn pull_request(&self) -> Option<&PullRequestRef> {
        match self {
            Subject::PullRequest(pr) => Some(pr),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => None,
        }
    }
}

crate::as_text!(Subject);

impl From<&PullRequestRef> for Subject {
    fn from(pr: &PullRequestRef) -> Subject {
        Subject::PullRequest(pr.clone())
    }
}

impl FromStr for Subject {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == Self::ROUTE {
            return Ok(Subject::Route);
        }
        let error = || SubjectError::Subject(text.to_owned());
        if RELEASE.is_match(text) {
            return text.parse().map(Subject::Release);
        }
        if let Some(found) = PUSH.captures(text) {
            return Ok(Subject::Push(PushRef {
                repo: found[1].parse().map_err(|_| error())?,
                branch: found[2].to_owned(),
            }));
        }
        text.parse().map(Subject::PullRequest).map_err(|_| error())
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Subject::PullRequest(pr) => pr.fmt(f),
            Subject::Release(release) => release.fmt(f),
            Subject::Push(push) => push.fmt(f),
            Subject::Route => f.write_str(Self::ROUTE),
        }
    }
}
