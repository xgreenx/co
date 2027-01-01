//! What a verdict judges: a PR, a release, a push, or the task's route.

use std::{
    borrow::Borrow,
    fmt,
    hash::{
        Hash,
        Hasher,
    },
    str::FromStr,
    sync::LazyLock,
    time::Duration,
};

use indexmap::Equivalent;
use regex::Regex;

use crate::{
    company::{
        BOARD_ACCOUNTS,
        OWNER_LOGIN,
    },
    default_branch::DefaultBranch,
    pattern,
    process::{
        Command,
        CommandRunner,
        Env,
    },
    refusal::{
        Refusal,
        Refuses,
    },
    row_id::ChangeId,
    text::Fold,
};

static PR_URL: LazyLock<Regex> =
    pattern!(r"^https://github\.com/([\w.-]+/[\w.-]+)/pull/(\d+)$");
/// A PR's link anywhere in a text.
static PR_LINK: LazyLock<Regex> =
    pattern!(r"https://github\.com/[\w.-]+/[\w.-]+/pull/\d+");
/// A workflow run's link, that of one of its attempts or jobs too.
static RUN_URL: LazyLock<Regex> = pattern!(
    r"^https://github\.com/([\w.-]+/[\w.-]+)/actions/runs/(\d+)(?:/(?:attempts|job)/\d+)*$"
);
static RELEASE: LazyLock<Regex> = pattern!(r"^release:([\w.-]+/[\w.-]+)@(\S+)$");
static PUSH: LazyLock<Regex> = pattern!(r"^push:([\w.-]+/[\w.-]+)@(\S+)$");
static REPO: LazyLock<Regex> = pattern!(r"^[\w.-]+/[\w.-]+$");
/// A git remote's address of a repository on GitHub, in each form git takes.
static REMOTE: LazyLock<Regex> = pattern!(
    r"^(?i:(?:https?|git)://(?:[^/?#@]*@)?github\.com/|ssh://(?:[^/?#@]*@)?github\.com(?::22)?/|(?:[^/:@]*@)?github\.com:)([\w.-]+/[\w.-]+?)(?:\.git)?/?$"
);

/// Where a clone keeps the branches of origin as it last heard of them.
const ORIGIN: &str = "refs/remotes/origin/";

/// git push resolves a destination without refs/ against the remote's refs, so heads/main lands on refs/heads/main.
const REF_PREFIXES: [&str; 4] = ["refs/", "heads/", "tags/", "remotes/"];
/// How long git has to judge a branch name.
const GIT_DEADLINE: Duration = Duration::from_secs(10);

/// A GitHub repository, `owner/name`. GitHub matches it without case, so the company keeps it lowercase.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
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
        OWNER_LOGIN
            .get()
            .into_iter()
            .chain(BOARD_ACCOUNTS.iter().copied())
            .any(|account| self.is_of(account))
    }

    /// Whether `account` holds it; GitHub matches an account without case too.
    pub fn is_of(&self, account: &str) -> bool {
        self.owner().eq_ignore_ascii_case(account)
    }

    /// Whose a clone is that no setting and no address at GitHub names.
    const CLONE: &str = "this.clone";

    /// That of one clone alone, which the letters and digits of `digest` tell.
    pub(crate) fn of_clone(digest: &str) -> Repo {
        Repo {
            text: format!("{}/{digest}", Repo::CLONE),
            slash: Repo::CLONE.len(),
        }
    }

    /// Whether GitHub could hold it: no account there has a dot in its name.
    pub fn is_on_github(&self) -> bool {
        !self.owner().contains('.')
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
                Some('.') => {
                    after.next().is_some_and(part)
                        && !text[at + name.len()..].starts_with(".git")
                }
                next => next.is_some_and(part),
            };
            !longer && !text[..at].ends_with(|c| part(c) || c == '.')
        })
    }
}

crate::as_text!(Repo);

impl Borrow<str> for Repo {
    fn borrow(&self) -> &str {
        &self.text
    }
}

impl Hash for Repo {
    /// As its text's, which [`Borrow`] asks.
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl FromStr for Repo {
    type Err = RepoError;

    /// Refuses any other spelling of a repo: a host, a URL, an scp address, a `.git` suffix or gh's `{owner}/{repo}`
    /// placeholders, each of which gh or GitHub may read as some repo, and `.` or `..`
    /// as a part, which leaves a folder.
    fn from_str(text: &str) -> Result<Repo, RepoError> {
        let name = text.to_lowercase();
        let named = REPO.is_match(text)
            && !name.ends_with(".git")
            && !name.split('/').any(|part| part == "." || part == "..");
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
    /// It names no change, where only a change is taken.
    #[error(
        "not a change: {0:?}; use its number, C-0001 or later, or https://github.com/<owner>/<repo>/pull/<n>"
    )]
    Change(String),
    /// It is no workflow run's link, where only a run is taken.
    #[error(
        "not a run's link: {0:?}; use https://github.com/<owner>/<repo>/actions/runs/<id>"
    )]
    Run(String),
    /// It is no release, where only a release is taken.
    #[error("not a release: {0:?}; use release:<owner>/<repo>@<tag>")]
    Release(String),
    /// It is nothing a verdict judges.
    #[error(
        "not a change, a release, a push or a route: {0:?}; use C-<n>, https://github.com/<owner>/<repo>/pull/<n>, \
         release:<owner>/<repo>@<tag>, push:<owner>/<repo>@<branch> or route"
    )]
    Subject(String),
}

impl Refuses for SubjectError {}

/// A pull request. On the wire it is its link, `https://github.com/<owner>/<repo>/pull/<n>`.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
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
        PR_LINK
            .find_iter(text)
            .filter_map(|link| link.as_str().parse().ok())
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

impl PullRequestRef {
    /// Whether `link` is that of something on its page, such as a comment. GitHub writes the letters of a repository as its owner
    /// does.
    pub fn holds(&self, link: &str) -> bool {
        link.split_once('#').is_some_and(|(page, part)| {
            !part.is_empty() && page.parse::<PullRequestRef>().is_ok_and(|pr| pr == *self)
        })
    }
}

crate::as_text!(PullRequestRef);

impl fmt::Display for PullRequestRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "https://github.com/{}/pull/{}", self.repo, self.number)
    }
}

/// What a change is called: its number in the task store, or the link of the pull request that shows it on GitHub.
/// Only the second is known to GitHub.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub enum ChangeName {
    /// Its number, `C-0001`.
    Number(ChangeId),
    /// Its pull request, by the link.
    PullRequest(PullRequestRef),
}

impl ChangeName {
    /// The pull request it names; none for a number.
    pub fn pull_request(&self) -> Option<&PullRequestRef> {
        match self {
            ChangeName::Number(_) => None,
            ChangeName::PullRequest(pr) => Some(pr),
        }
    }
}

crate::as_text!(ChangeName);

/// As the name it holds, so that a map keyed by a change finds it by a pull request's link too.
impl Hash for ChangeName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            ChangeName::Number(number) => number.hash(state),
            ChangeName::PullRequest(pr) => pr.hash(state),
        }
    }
}

impl Equivalent<ChangeName> for PullRequestRef {
    fn equivalent(&self, name: &ChangeName) -> bool {
        name.pull_request() == Some(self)
    }
}

/// Whatever names a change: its name, or the pull request that shows it.
pub trait NamesChange: Hash + Equivalent<ChangeName> + fmt::Display {
    /// What a verdict on the change judges.
    fn subject(&self) -> Subject;
    /// The name as a record holds it.
    fn name(&self) -> ChangeName;
    /// Whether it is `name`.
    fn is(&self, name: &ChangeName) -> bool {
        self.equivalent(name)
    }
}

impl NamesChange for ChangeName {
    fn subject(&self) -> Subject {
        self.into()
    }

    fn name(&self) -> ChangeName {
        self.clone()
    }
}

impl NamesChange for PullRequestRef {
    fn subject(&self) -> Subject {
        self.into()
    }

    fn name(&self) -> ChangeName {
        self.clone().into()
    }
}

impl From<ChangeId> for ChangeName {
    fn from(number: ChangeId) -> ChangeName {
        ChangeName::Number(number)
    }
}

impl From<PullRequestRef> for ChangeName {
    fn from(pr: PullRequestRef) -> ChangeName {
        ChangeName::PullRequest(pr)
    }
}

impl FromStr for ChangeName {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let number = text.parse().map(ChangeName::Number);
        number
            .or_else(|_| text.parse().map(ChangeName::PullRequest))
            .map_err(|_| SubjectError::Change(text.to_owned()))
    }
}

impl fmt::Display for ChangeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChangeName::Number(number) => number.fmt(f),
            ChangeName::PullRequest(pr) => pr.fmt(f),
        }
    }
}

/// A run of a GitHub workflow. On the wire it is its link, `https://github.com/<owner>/<repo>/actions/runs/<id>`.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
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
        write!(
            f,
            "https://github.com/{}/actions/runs/{}",
            self.repo, self.id
        )
    }
}

/// A release, by its tag.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct ReleaseRef {
    /// Its repository.
    pub repo: Repo,
    /// The tag.
    pub tag: String,
}

crate::as_text!(ReleaseRef);

/// `release:owner/name@tag`.
impl FromStr for ReleaseRef {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<ReleaseRef, SubjectError> {
        let error = || SubjectError::Release(text.to_owned());
        let found = RELEASE.captures(text).ok_or_else(error)?;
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

/// A branch of a repository: where a reviewed push lands, or where a row's pushed work stands.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct PushRef {
    /// Its repository.
    pub repo: Repo,
    /// The branch it lands on.
    pub branch: String,
}

impl PushRef {
    /// The branch of `repo` on origin that holds the commit a clone stands on: the one its branch follows, else the one of
    /// the same name; none where neither is at that commit, and for a clone on no branch. Origin's default branch `main`,
    /// which a new one follows before its first commit, holds no work of the clone. `git` answers a question about the clone,
    /// none where it fails.
    pub fn pushed<E>(
        repo: Repo,
        main: &DefaultBranch,
        git: impl Fn(&[&str]) -> Result<Option<String>, E>,
    ) -> Result<Option<PushRef>, E> {
        let Some(own) = git(&["symbolic-ref", "-q", "HEAD"])? else {
            return Ok(None);
        };
        let follows = git(&["for-each-ref", "--format=%(upstream)", &own])?;
        let at_head = git(&[
            "for-each-ref",
            "--points-at=HEAD",
            "--format=%(refname)",
            ORIGIN,
        ])?;
        let at_head = at_head.unwrap_or_default();
        let follows = follows
            .as_deref()
            .and_then(|name| name.strip_prefix(ORIGIN));
        let named = [follows, own.strip_prefix("refs/heads/")];
        let mut own_work = named
            .into_iter()
            .flatten()
            .filter(|name| *name != main.name);
        let branch = own_work.find(|branch| {
            let mut there = at_head.lines().filter_map(|name| name.strip_prefix(ORIGIN));
            there.any(|name| name == *branch)
        });
        Ok(branch.map(|branch| PushRef {
            repo,
            branch: branch.to_owned(),
        }))
    }

    /// Why no push may be judged for this branch: a name that git refuses as one.
    pub fn refusal(&self, runner: &impl CommandRunner) -> Result<(), Refusal> {
        let folded = self.branch.fold();
        if REF_PREFIXES.iter().any(|p| folded.starts_with(p)) {
            return Err(Refusal::new(format!(
                "a reviewed push never lands on {}; name the PR's own branch.",
                self.branch
            )));
        }
        let argv = ["check-ref-format", "--branch", self.branch.as_str()];
        let checked =
            runner.run(&Command::git(argv, GIT_DEADLINE).env(Env::current().real()));
        let accepted = checked.is_ok_and(|done| {
            done.succeeded()
                && String::from_utf8_lossy(&done.stdout).trim() == self.branch.as_str()
        });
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
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub enum Subject {
    /// A change, by its number in the task store, `C-0001`.
    Change(ChangeId),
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

    /// The repository it is in; none for the route, and for a change, whose own record names it.
    pub fn repo(&self) -> Option<&Repo> {
        match self {
            Subject::PullRequest(PullRequestRef { repo, .. })
            | Subject::Release(ReleaseRef { repo, .. })
            | Subject::Push(PushRef { repo, .. }) => Some(repo),
            Subject::Change(_) | Subject::Route => None,
        }
    }

    /// The pull request it is; none for any other.
    pub fn pull_request(&self) -> Option<&PullRequestRef> {
        match self {
            Subject::PullRequest(pr) => Some(pr),
            Subject::Change(_)
            | Subject::Release(_)
            | Subject::Push(_)
            | Subject::Route => None,
        }
    }

    /// The name of the change it is; none for any other.
    pub fn change(&self) -> Option<ChangeName> {
        match self {
            Subject::Change(number) => Some(ChangeName::Number(*number)),
            Subject::PullRequest(pr) => Some(ChangeName::PullRequest(pr.clone())),
            Subject::Release(_) | Subject::Push(_) | Subject::Route => None,
        }
    }
}

crate::as_text!(Subject);

impl From<&ChangeName> for Subject {
    fn from(name: &ChangeName) -> Subject {
        match name {
            ChangeName::Number(number) => Subject::Change(*number),
            ChangeName::PullRequest(pr) => pr.into(),
        }
    }
}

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
        let name: ChangeName = text.parse().map_err(|_| error())?;
        Ok(Subject::from(&name))
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Subject::Change(number) => number.fmt(f),
            Subject::PullRequest(pr) => pr.fmt(f),
            Subject::Release(release) => release.fmt(f),
            Subject::Push(push) => push.fmt(f),
            Subject::Route => f.write_str(Self::ROUTE),
        }
    }
}
