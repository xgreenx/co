//! `github.read`: what a command reads of GitHub on the owner's login, asked of the daemon, which alone holds it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt::Display,
    path::Path,
    str::FromStr,
    time::Duration,
};

use co_core::{
    Clock as _,
    PrState,
    PullRequestRef,
    ReleaseRef,
    Repo,
    RunRef,
    Sha,
    SystemClock,
    daemon::{
        self,
        Daemon,
        Route,
        Unanswered,
    },
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use thiserror::Error;

use crate::github::{
    GitHub,
    Result,
    actions::{
        ActionsRun,
        Annotation,
        Issue,
        IssueText,
        JobAttempt,
        Landed,
        RunStand,
        WorkflowRun,
    },
    answers::Answers,
    commit::Commit,
    error::{
        Cause,
        GitHubError,
    },
    gh::Gh,
    held::in_parts,
    pull_request::{
        Activity,
        BranchChecks,
        Carrier,
        Ci,
        Compare,
        FileDiff,
        GitHubReview,
        Head,
        Headline,
        Look,
        MergeState,
        Merged,
        Note,
        OpenHead,
        OpenPull,
        Opened,
        PostId,
        PrText,
        PullRequest,
        SearchHit,
        SearchKind,
        Settlement,
        Spoken,
        Tips,
    },
    record::HeadRecord,
    touched::Touched,
};

/// How long a command waits for the daemon's answer: it looks at who may read the repository before the read, which
/// takes several calls of GitHub.
const ANSWERS: Duration = Duration::from_secs(185);

/// How many files are asked of the daemon's copy at once: its answer has a longest length.
const TOGETHER: usize = 256;

/// How long a read waits before it asks the daemon again for one of the member's places.
pub const PLACE: Duration = Duration::from_millis(500);

/// `github.read`: one read of GitHub.
pub struct GitHubReadRoute;

impl Route for GitHubReadRoute {
    const NAME: &'static str = "github.read";
    type Ask = Read;
    type Answer = Told;
    /// A second read does no harm.
    const WRITES: bool = false;
}

/// The daemon's answer to a [`Read`].
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Told {
    /// What the method of [`GitHub`] gives that the read names.
    Read(Box<RawValue>),
    /// GitHub's list is cut short, as [`GitHubError::Capped`] says.
    Capped {
        /// The list.
        what: String,
        /// How many it listed.
        listed: usize,
        /// GitHub's cap.
        cap: usize,
    },
    /// The files asked for are too long for one answer, as [`GitHubError::TooLong`] says.
    TooLong {
        /// The files.
        what: String,
        /// How many bytes they hold.
        bytes: u64,
        /// How many one answer gives.
        most: u64,
    },
    /// More commits than a list holds, as [`GitHubError::TooMany`] says.
    TooMany {
        /// The range.
        what: String,
        /// How many a list holds.
        most: usize,
    },
    /// The read failed.
    Unread(Cause),
    /// As many of the member's reads run as may at once. The answer comes at once, so that who waits holds no connection.
    Full,
}

impl From<GitHubError> for Told {
    fn from(error: GitHubError) -> Told {
        match error {
            GitHubError::Capped { what, listed, cap } => {
                Told::Capped { what, listed, cap }
            }
            GitHubError::TooLong { what, bytes, most } => {
                Told::TooLong { what, bytes, most }
            }
            GitHubError::TooMany { what, most } => Told::TooMany { what, most },
            error => Told::Unread(Cause::from(&error)),
        }
    }
}

/// A text that is no name of a branch, a tag or a commit.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no name of a branch, a tag or a commit")]
pub struct NoRefName(String);

impl From<NoRefName> for GitHubError {
    fn from(why: NoRefName) -> GitHubError {
        GitHubError::untold(why)
    }
}

/// The name of a branch, a tag or a commit, by git's own rules: it leads into no other repository and no other route.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RefName(String);

impl RefName {
    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RefName {
    type Error = NoRefName;

    fn try_from(name: String) -> Result<RefName, NoRefName> {
        let apart =
            |c: char| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c);
        let step = |step: &str| {
            !step.is_empty() && !step.starts_with('.') && !step.ends_with(".lock")
        };
        let whole = !name.contains(apart)
            && !name.contains("..")
            && !name.contains("@{")
            && !name.starts_with('-')
            && !name.ends_with('.')
            && name != "@"
            && name.split('/').all(step);
        if whole {
            Ok(RefName(name))
        } else {
            Err(NoRefName(name))
        }
    }
}

impl FromStr for RefName {
    type Err = NoRefName;

    fn from_str(name: &str) -> Result<RefName, NoRefName> {
        name.to_owned().try_into()
    }
}

impl From<RefName> for String {
    fn from(name: RefName) -> String {
        name.0
    }
}

/// How a pull request is named in its repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    /// By its number.
    Number(u64),
    /// By its branch, where it is open.
    Branch(RefName),
}

/// A read that the daemon makes, by the method of [`GitHub`] it stands for. Each names the repositories it shows, and
/// carries no text that GitHub reads as a query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(
    missing_docs,
    reason = "each variant is the method it is named for, with that method's arguments"
)]
pub enum Read {
    PullRequest {
        repo: Repo,
        named: Named,
    },
    Touched {
        pr: PullRequestRef,
    },
    Checks {
        prs: Vec<PullRequestRef>,
    },
    MergeStates {
        prs: Vec<PullRequestRef>,
    },
    Heads {
        prs: Vec<PullRequestRef>,
    },
    PrStates {
        prs: Vec<PullRequestRef>,
    },
    Activity {
        prs: Vec<PullRequestRef>,
    },
    Looks {
        prs: Vec<PullRequestRef>,
    },
    Settlements {
        prs: Vec<PullRequestRef>,
    },
    ChangedFiles {
        pr: PullRequestRef,
        head: Sha,
    },
    PrFiles {
        pr: PullRequestRef,
    },
    Compare {
        repo: Repo,
        base: RefName,
        head: RefName,
    },
    /// The compare of two commits in the daemon's copy of the repository.
    Copied {
        repo: Repo,
        base: Sha,
        head: Sha,
    },
    /// The texts of files at a commit in the daemon's copy of the repository.
    CopiedTexts {
        repo: Repo,
        paths: Vec<String>,
        at: Sha,
    },
    PrCommits {
        pr: PullRequestRef,
    },
    MergedBelow {
        pr: PullRequestRef,
    },
    Reviews {
        pr: PullRequestRef,
    },
    Conversation {
        pr: PullRequestRef,
    },
    Inline {
        pr: PullRequestRef,
    },
    ByInsider {
        pr: PullRequestRef,
        posted: PostId,
    },
    PrText {
        pr: PullRequestRef,
    },
    RepoDefaultBranch {
        repo: Repo,
    },
    BranchChecks {
        repo: Repo,
        branch: RefName,
    },
    Guarded {
        repo: Repo,
        branch: RefName,
    },
    OpenPr {
        repo: Repo,
        branch: RefName,
    },
    OpenPulls {
        repo: Repo,
    },
    Annotations {
        repo: Repo,
        check_run: u64,
    },
    FileTexts {
        repo: Repo,
        paths: Vec<String>,
        at: RefName,
    },
    IssueText {
        issue: PullRequestRef,
    },
}

impl Read {
    /// The repositories whose data it shows.
    pub fn repos(&self) -> Vec<&Repo> {
        match self {
            Read::PullRequest { repo, .. }
            | Read::Compare { repo, .. }
            | Read::Copied { repo, .. }
            | Read::CopiedTexts { repo, .. }
            | Read::RepoDefaultBranch { repo }
            | Read::BranchChecks { repo, .. }
            | Read::Guarded { repo, .. }
            | Read::OpenPr { repo, .. }
            | Read::OpenPulls { repo }
            | Read::Annotations { repo, .. }
            | Read::FileTexts { repo, .. } => vec![repo],
            Read::Checks { prs }
            | Read::MergeStates { prs }
            | Read::Heads { prs }
            | Read::PrStates { prs }
            | Read::Activity { prs }
            | Read::Looks { prs }
            | Read::Settlements { prs } => prs.iter().map(|pr| &pr.repo).collect(),
            Read::Touched { pr }
            | Read::ChangedFiles { pr, .. }
            | Read::PrFiles { pr }
            | Read::PrCommits { pr }
            | Read::MergedBelow { pr }
            | Read::Reviews { pr }
            | Read::Conversation { pr }
            | Read::Inline { pr }
            | Read::ByInsider { pr, .. }
            | Read::PrText { pr }
            | Read::IssueText { issue: pr } => vec![&pr.repo],
        }
    }

    /// What `github` answers.
    pub fn of(&self, github: &impl GitHub) -> Told {
        self.answer(github).unwrap_or_else(Told::from)
    }

    fn answer(&self, github: &impl GitHub) -> Result<Told> {
        match self {
            Read::PullRequest { repo, named } => {
                Told::whole(&Self::pull_request(github, repo, named)?)
            }
            Read::Touched { pr } => Told::whole(&github.touched(pr)?),
            Read::Checks { prs } => Told::whole(&github.checks(prs)?),
            Read::MergeStates { prs } => Told::whole(&github.merge_states(prs)?),
            Read::Heads { prs } => Told::whole(&github.heads(prs)?),
            Read::PrStates { prs } => Told::whole(&github.pr_states(prs)?),
            Read::Activity { prs } => Told::whole(&github.activity(prs)?),
            Read::Looks { prs } => Told::whole(&github.looks(prs)?),
            Read::Settlements { prs } => Told::whole(&github.settlements(prs)?),
            Read::ChangedFiles { pr, head } => {
                Told::whole(&Self::changed_files(github, pr, head)?)
            }
            Read::PrFiles { pr } => Told::whole(&github.pr_files(pr)?),
            Read::Compare { repo, base, head } => {
                Told::whole(&github.compare(repo, base.as_str(), head.as_str())?)
            }
            Read::Copied { repo, base, head } => {
                Told::whole(&github.whole_compare(repo, base, head)?)
            }
            Read::PrCommits { pr } => Told::whole(&github.pr_commits(pr)?),
            Read::MergedBelow { pr } => Told::whole(&github.merged_below(pr)?),
            Read::Reviews { pr } => Told::whole(&github.reviews(pr)?),
            Read::Conversation { pr } => Told::whole(&github.conversation(pr)?),
            Read::Inline { pr } => Told::whole(&github.inline(pr)?),
            Read::ByInsider { pr, posted } => {
                Told::whole(&github.by_insider(pr, *posted)?)
            }
            Read::PrText { pr } => Told::whole(&github.pr_text(pr)?),
            Read::RepoDefaultBranch { repo } => {
                Told::whole(&github.repo_default_branch(repo)?)
            }
            Read::BranchChecks { repo, branch } => {
                Told::whole(&github.branch_checks(repo, branch.as_str())?)
            }
            Read::Guarded { repo, branch } => {
                Told::whole(&github.guarded(repo, branch.as_str())?)
            }
            Read::OpenPr { repo, branch } => {
                Told::whole(&github.open_pr(repo, branch.as_str())?)
            }
            Read::OpenPulls { repo } => Told::whole(&github.open_pulls(repo)?),
            Read::Annotations { repo, check_run } => {
                Told::whole(&github.annotations(repo, *check_run)?)
            }
            Read::CopiedTexts { repo, paths, at } => {
                Self::file_texts(github, repo, paths, at.as_str())
            }
            Read::FileTexts { repo, paths, at } => {
                Self::file_texts(github, repo, paths, at.as_str())
            }
            Read::IssueText { issue } => Told::whole(&github.issue_text(issue)?),
        }
    }

    /// The text of each of `paths` of `repo` at `at`.
    fn file_texts(
        github: &impl GitHub,
        repo: &Repo,
        paths: &[String],
        at: &str,
    ) -> Result<Told> {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        Told::whole(&github.file_texts(repo, &paths, at)?)
    }

    /// The paths at `head`. The request is read here: `github` may keep the list by its base, so no caller names that.
    fn changed_files(
        github: &impl GitHub,
        pr: &PullRequestRef,
        head: &Sha,
    ) -> Result<Vec<String>> {
        let url = pr.to_string();
        let read = github.pull_request(Some(&url), None, Path::new("/"))?;
        if read.head_sha != *head {
            return Err(GitHubError::Moved {
                url,
                head: head.clone(),
                now: read.head_sha,
            });
        }
        github.changed_files(&read)
    }

    fn pull_request(
        github: &impl GitHub,
        repo: &Repo,
        named: &Named,
    ) -> Result<PullRequest> {
        let pr =
            match named {
                Named::Number(number) => PullRequestRef {
                    repo: repo.clone(),
                    number: *number,
                },
                Named::Branch(branch) => github
                    .open_pr(repo, branch.as_str())?
                    .ok_or_else(|| GitHubError::NoRef {
                        repo: repo.clone(),
                        refs: format!("open pull request of {}", branch.as_str()),
                    })?,
            };
        github.pull_request(Some(&pr.to_string()), None, Path::new("/"))
    }
}

impl Told {
    /// `read`, for whoever asked for it.
    pub fn of(read: Result<impl Serialize>) -> Told {
        read.and_then(|answer| Told::whole(&answer))
            .unwrap_or_else(Told::from)
    }

    fn whole(answer: &impl Serialize) -> Result<Told> {
        Ok(Told::Read(
            to_raw_value(answer).map_err(GitHubError::untold)?,
        ))
    }
}

/// GitHub for a command. What the App reads whole, it reads by itself; what takes the owner's login, it asks the
/// daemon. Without the daemon's answer it goes on by itself only where that login is open to it.
pub struct DaemonReads<D, G> {
    /// GitHub as the App alone, which refuses with [`GitHubError::OwnersLogin`] what takes the owner's login.
    pub app: G,
    /// Who holds the owner's login; none where no daemon can be asked.
    pub daemon: Option<D>,
    /// GitHub on the owner's login too; none where it is closed to this process.
    pub open: Option<G>,
}

impl<D> DaemonReads<D, Gh> {
    /// The same, reading on the owner's login once the App's limit is used up.
    #[must_use]
    pub fn with_reserve(self) -> Self {
        Self {
            app: self.app.with_reserve(),
            open: self.open.map(Gh::with_reserve),
            ..self
        }
    }
}

impl<D: Daemon, G: GitHub> DaemonReads<D, G> {
    /// What `read` reads as the App; where that takes the owner's login, what the daemon answers to `ask`.
    fn read<T: DeserializeOwned>(
        &self,
        read: impl Fn(&G) -> Result<T>,
        ask: impl FnOnce() -> Result<Read>,
    ) -> Result<T> {
        match read(&self.app) {
            Err(error) if error.closed() => self.owners(read, ask),
            read => read,
        }
    }

    /// The same of many pull requests: the daemon is asked for those alone that the App may not read.
    fn read_each<T: DeserializeOwned>(
        &self,
        prs: &[PullRequestRef],
        read: impl Fn(&G, &[PullRequestRef]) -> Result<Answers<T>>,
        ask: impl Fn(Vec<PullRequestRef>) -> Read,
    ) -> Result<Answers<T>> {
        let owners = |prs: &[PullRequestRef]| {
            self.owners(|github| read(github, prs), || Ok(ask(prs.to_vec())))
        };
        Self::each(read(&self.app, prs), prs, owners)
    }

    /// What `read` reads as the App, or in this process on the owner's login: the daemon has no such read.
    fn alone<T>(&self, read: impl Fn(&G) -> Result<T>) -> Result<T> {
        match (read(&self.app), &self.open) {
            (Err(error), Some(open)) if error.closed() => read(open),
            (read, _) => read,
        }
    }

    /// The same of many pull requests: those alone that the App may not read are read on the owner's login.
    fn alone_each<T>(
        &self,
        prs: &[PullRequestRef],
        read: impl Fn(&G, &[PullRequestRef]) -> Result<Answers<T>>,
    ) -> Result<Answers<T>> {
        let owners = |prs: &[PullRequestRef]| match &self.open {
            Some(open) => read(open, prs),
            None => Err(GitHubError::OwnersLogin),
        };
        Self::each(read(&self.app, prs), prs, owners)
    }

    /// `app`, the App's answer on `prs`, with what `owners` answers on those that take the owner's login.
    fn each<T>(
        app: Result<Answers<T>>,
        prs: &[PullRequestRef],
        owners: impl Fn(&[PullRequestRef]) -> Result<Answers<T>>,
    ) -> Result<Answers<T>> {
        let (mut told, mut unread) = match app {
            Err(error) if error.closed() => return owners(prs),
            app => app?.apart(),
        };
        let left = unread.take_closed();
        if !left.is_empty() {
            let (more, missing) = Answers::of(owners(&left), &left).apart();
            told.extend(more);
            unread.extend(missing);
        }
        Ok(Answers::new(told, unread))
    }

    /// What the daemon answers to `ask`, or `read` in this process where the owner's login is open to it.
    fn owners<T: DeserializeOwned>(
        &self,
        read: impl Fn(&G) -> Result<T>,
        ask: impl FnOnce() -> Result<Read>,
    ) -> Result<T> {
        let why = match ask().and_then(|ask| self.told(&ask)) {
            Ok(told) => return told.read(),
            Err(why) => why,
        };
        match &self.open {
            Some(open) => {
                tracing::debug!(%why, "co: read in this process");
                read(open)
            }
            None => Err(why),
        }
    }

    /// The text of each of `paths` at the commit `at`, from the daemon's copy of `repo`.
    fn copied_texts(
        &self,
        repo: &Repo,
        paths: &[&str],
        at: &Sha,
    ) -> Result<HashMap<String, Option<String>>> {
        let mut texts = HashMap::new();
        for some in paths.chunks(TOGETHER) {
            texts.extend(in_parts(some, |some| {
                let ask = Read::CopiedTexts {
                    repo: repo.clone(),
                    paths: some.iter().map(|&path| path.to_owned()).collect(),
                    at: at.clone(),
                };
                self.told(&ask)?.read()
            })?);
        }
        Ok(texts)
    }

    /// What the daemon answers to `ask`, which it reads in its copy of the repository; `other` where it does not. Its
    /// reason stands where that takes the owner's login, which this process does not use, and where there are too many
    /// commits for a list: GitHub would list the first of them and not say so.
    fn copied<T: DeserializeOwned>(
        &self,
        ask: &Read,
        other: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.told(ask).and_then(Told::read).or_else(|why| {
            if matches!(why, GitHubError::TooMany { .. }) {
                return Err(why);
            }
            tracing::debug!(%why, "co: read of GitHub");
            match other() {
                Err(error) if error.closed() => Err(why),
                read => read,
            }
        })
    }

    /// The daemon's answer to `ask`, or why it gave none.
    fn told(&self, ask: &Read) -> Result<Told> {
        let daemon = self.daemon.as_ref();
        let daemon =
            daemon.ok_or_else(|| GitHubError::untold("there is no daemon to ask"))?;
        loop {
            match daemon::ask::<GitHubReadRoute>(daemon, ask, ANSWERS)? {
                Told::Full => SystemClock.sleep(PLACE),
                told => return Ok(told),
            }
        }
    }
}

impl Told {
    /// The answer as the type of the method it was asked for.
    fn read<T: DeserializeOwned>(self) -> Result<T> {
        match self {
            Told::Read(answer) => {
                serde_json::from_str(answer.get()).map_err(GitHubError::untold)
            }
            Told::Full => Err(GitHubError::untold(
                "as many of your reads run as may at once",
            )),
            Told::Capped { what, listed, cap } => {
                Err(GitHubError::Capped { what, listed, cap })
            }
            Told::TooLong { what, bytes, most } => {
                Err(GitHubError::TooLong { what, bytes, most })
            }
            Told::TooMany { what, most } => Err(GitHubError::TooMany { what, most }),
            Told::Unread(cause) => Err(GitHubError::Told(cause)),
        }
    }
}

impl<D: Daemon + Sync, G: GitHub> GitHub for DaemonReads<D, G> {
    fn pull_request(
        &self,
        pr: Option<&str>,
        repo: Option<&Repo>,
        cwd: &Path,
    ) -> Result<PullRequest> {
        self.read(
            |github| github.pull_request(pr, repo, cwd),
            || {
                let text =
                    pr.ok_or_else(|| GitHubError::untold("name the pull request"))?;
                if let Ok(PullRequestRef { repo, number }) = text.parse() {
                    let named = Named::Number(number);
                    return Ok(Read::PullRequest { repo, named });
                }
                let repo = repo.ok_or_else(|| {
                    GitHubError::untold("name the pull request's repository")
                })?;
                let repo = repo.clone();
                let named = match text.parse() {
                    Ok(number) => Named::Number(number),
                    Err(_) => Named::Branch(text.parse()?),
                };
                Ok(Read::PullRequest { repo, named })
            },
        )
    }

    fn search(
        &self,
        kind: SearchKind,
        owners: &[&str],
        flags: &[&str],
    ) -> Result<Vec<SearchHit>> {
        // The daemon takes none: a filter's text could lead out of the repositories a member may read.
        self.alone(|github| github.search(kind, owners, flags))
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>> {
        self.read_each(
            prs,
            |github, prs| github.activity(prs),
            |prs| Read::Activity { prs },
        )
    }

    fn touched(&self, pr: &PullRequestRef) -> Result<Touched> {
        self.read(
            |github| github.touched(pr),
            || Ok(Read::Touched { pr: pr.clone() }),
        )
    }

    fn head_record(&self, pr: &PullRequestRef) -> Result<HeadRecord> {
        self.alone(|github| github.head_record(pr))
    }

    fn checks(&self, prs: &[PullRequestRef]) -> Result<Answers<Ci>> {
        self.read_each(
            prs,
            |github, prs| github.checks(prs),
            |prs| Read::Checks { prs },
        )
    }

    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<Answers<MergeState>> {
        self.read_each(
            prs,
            |github, prs| github.merge_states(prs),
            |prs| Read::MergeStates { prs },
        )
    }

    fn heads(&self, prs: &[PullRequestRef]) -> Result<Answers<Head>> {
        self.read_each(
            prs,
            |github, prs| github.heads(prs),
            |prs| Read::Heads { prs },
        )
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>> {
        self.read_each(
            prs,
            |github, prs| github.pr_states(prs),
            |prs| Read::PrStates { prs },
        )
    }

    fn tips(&self, prs: &[PullRequestRef]) -> Result<Answers<Tips>> {
        self.alone_each(prs, |github, prs| github.tips(prs))
    }

    fn changed_paths(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<Option<Vec<String>>>> {
        self.alone_each(prs, |github, prs| github.changed_paths(prs))
    }

    fn looks(&self, prs: &[PullRequestRef]) -> Result<Answers<Look>> {
        self.read_each(
            prs,
            |github, prs| github.looks(prs),
            |prs| Read::Looks { prs },
        )
    }

    fn settlements(&self, prs: &[PullRequestRef]) -> Result<Answers<Settlement>> {
        self.read_each(
            prs,
            |github, prs| github.settlements(prs),
            |prs| Read::Settlements { prs },
        )
    }

    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>> {
        let ask = Read::ChangedFiles {
            pr: pr.reference.clone(),
            head: pr.head_sha.clone(),
        };
        self.copied(&ask, || self.alone(|github| github.changed_files(pr)))
    }

    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<FileDiff>> {
        let ask = Read::PrFiles { pr: pr.clone() };
        self.copied(&ask, || self.alone(|github| github.pr_files(pr)))
    }

    fn parents(&self, repo: &Repo, sha: &Sha) -> Result<Vec<Sha>> {
        self.alone(|github| github.parents(repo, sha))
    }

    fn compare(&self, repo: &Repo, base: &str, head: &str) -> Result<Compare> {
        self.read(
            |github| github.compare(repo, base, head),
            || {
                Ok(Read::Compare {
                    repo: repo.clone(),
                    base: base.parse()?,
                    head: head.parse()?,
                })
            },
        )
    }

    fn whole_compare(&self, repo: &Repo, base: &Sha, head: &Sha) -> Result<Compare> {
        let ask = Read::Copied {
            repo: repo.clone(),
            base: base.clone(),
            head: head.clone(),
        };
        self.copied(&ask, || self.compare(repo, base.as_str(), head.as_str()))
    }

    fn known(&self, repo: &Repo, commits: &BTreeSet<Sha>) -> Result<BTreeSet<Sha>> {
        self.alone(|github| github.known(repo, commits))
    }

    fn carriers(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeMap<Sha, Vec<Carrier>>> {
        self.alone(|github| github.carriers(repo, commits))
    }

    fn contains(&self, repo: &Repo, ancestor: &Sha, head: &str) -> Result<bool> {
        self.alone(|github| github.contains(repo, ancestor, head))
    }

    fn ahead(&self, repo: &Repo, base: &Sha, head: &str) -> Result<u64> {
        self.alone(|github| github.ahead(repo, base, head))
    }

    fn merge_base(&self, repo: &Repo, base: &str, head: &str) -> Result<Sha> {
        self.alone(|github| github.merge_base(repo, base, head))
    }

    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<Sha>> {
        let ask = Read::PrCommits { pr: pr.clone() };
        self.copied(&ask, || self.alone(|github| github.pr_commits(pr)))
    }

    fn merged_below(&self, pr: &PullRequestRef) -> Result<Vec<Merged>> {
        self.read(
            |github| github.merged_below(pr),
            || Ok(Read::MergedBelow { pr: pr.clone() }),
        )
    }

    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>> {
        self.read(
            |github| github.reviews(pr),
            || Ok(Read::Reviews { pr: pr.clone() }),
        )
    }

    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>> {
        self.read(
            |github| github.conversation(pr),
            || Ok(Read::Conversation { pr: pr.clone() }),
        )
    }

    fn inline(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>> {
        self.read(
            |github| github.inline(pr),
            || Ok(Read::Inline { pr: pr.clone() }),
        )
    }

    fn by_insider(&self, pr: &PullRequestRef, posted: PostId) -> Result<bool> {
        self.read(
            |github| github.by_insider(pr, posted),
            || {
                Ok(Read::ByInsider {
                    pr: pr.clone(),
                    posted,
                })
            },
        )
    }

    fn pr_text(&self, pr: &PullRequestRef) -> Result<PrText> {
        self.read(
            |github| github.pr_text(pr),
            || Ok(Read::PrText { pr: pr.clone() }),
        )
    }

    fn repo_default_branch(&self, repo: &Repo) -> Result<String> {
        self.read(
            |github| github.repo_default_branch(repo),
            || Ok(Read::RepoDefaultBranch { repo: repo.clone() }),
        )
    }

    fn branch_checks(&self, repo: &Repo, branch: &str) -> Result<BranchChecks> {
        self.read(
            |github| github.branch_checks(repo, branch),
            || {
                Ok(Read::BranchChecks {
                    repo: repo.clone(),
                    branch: branch.parse()?,
                })
            },
        )
    }

    fn guarded(&self, repo: &Repo, branch: &str) -> Result<bool> {
        self.read(
            |github| github.guarded(repo, branch),
            || {
                Ok(Read::Guarded {
                    repo: repo.clone(),
                    branch: branch.parse()?,
                })
            },
        )
    }

    fn open_pr(&self, repo: &Repo, branch: &str) -> Result<Option<PullRequestRef>> {
        self.read(
            |github| github.open_pr(repo, branch),
            || {
                Ok(Read::OpenPr {
                    repo: repo.clone(),
                    branch: branch.parse()?,
                })
            },
        )
    }

    fn head_runs(&self, repo: &Repo, sha: &Sha) -> Result<Vec<ActionsRun>> {
        self.alone(|github| github.head_runs(repo, sha))
    }

    fn run_stand(&self, run: &RunRef) -> Result<RunStand> {
        self.alone(|github| github.run_stand(run))
    }

    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<u64>> {
        self.alone(|github| github.run_jobs(repo, run))
    }

    fn job_attempts(&self, repo: &Repo, run: u64) -> Result<Vec<JobAttempt>> {
        self.alone(|github| github.job_attempts(repo, run))
    }

    fn job_log(&self, repo: &Repo, job: u64) -> Result<String> {
        self.alone(|github| github.job_log(repo, job))
    }

    fn runs(
        &self,
        repo: &Repo,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>> {
        self.alone(|github| github.runs(repo, workflow, event, branch))
    }

    fn queued_runs(
        &self,
        repo: &Repo,
        workflow: &str,
        branch: &str,
    ) -> Result<Vec<WorkflowRun>> {
        self.alone(|github| github.queued_runs(repo, workflow, branch))
    }

    fn workflow_run(&self, run: &RunRef, workflow: &str) -> Result<WorkflowRun> {
        self.alone(|github| github.workflow_run(run, workflow))
    }

    fn merged(
        &self,
        repo: &Repo,
        head: &str,
        after: Option<&Sha>,
    ) -> Result<Vec<Landed>> {
        self.alone(|github| github.merged(repo, head, after))
    }

    fn opened_by(&self, repo: &Repo, author: &str) -> Result<Vec<Opened>> {
        self.alone(|github| github.opened_by(repo, author))
    }

    fn newest(&self, repo: &Repo) -> Result<Vec<Headline>> {
        self.alone(|github| github.newest(repo))
    }

    fn repositories(&self, owner: &str) -> Result<Vec<Repo>> {
        self.alone(|github| github.repositories(owner))
    }

    fn open_pulls(&self, repo: &Repo) -> Result<Vec<OpenPull>> {
        self.read(
            |github| github.open_pulls(repo),
            || Ok(Read::OpenPulls { repo: repo.clone() }),
        )
    }

    // The daemon alone follows whole accounts, and it reads by itself.
    fn open_heads(&self, repos: &[Repo]) -> BTreeMap<Repo, Result<Vec<OpenHead>>> {
        self.app.open_heads(repos)
    }

    fn annotations(&self, repo: &Repo, check_run: u64) -> Result<Vec<Annotation>> {
        self.read(
            |github| github.annotations(repo, check_run),
            || {
                Ok(Read::Annotations {
                    repo: repo.clone(),
                    check_run,
                })
            },
        )
    }

    fn file_texts(
        &self,
        repo: &Repo,
        paths: &[&str],
        git_ref: &str,
    ) -> Result<HashMap<String, Option<String>>> {
        // What a commit holds never changes, so the daemon's copy answers for GitHub.
        if let Ok(at) = git_ref.parse() {
            match self.copied_texts(repo, paths, &at) {
                Ok(texts) => return Ok(texts),
                Err(why) => tracing::debug!(%why, "co: files read by GitHub"),
            }
        }
        self.read(
            |github| github.file_texts(repo, paths, git_ref),
            || {
                Ok(Read::FileTexts {
                    repo: repo.clone(),
                    paths: paths.iter().map(|path| (*path).to_owned()).collect(),
                    at: git_ref.parse()?,
                })
            },
        )
    }

    fn published(&self, release: &ReleaseRef) -> Result<bool> {
        self.alone(|github| github.published(release))
    }

    fn built(&self, file: &Path, commit: &Commit, workflow: &str) -> Result<()> {
        self.alone(|github| github.built(file, commit, workflow))
    }

    fn issues(&self, repo: &Repo, label: &str, creator: &str) -> Result<Vec<Issue>> {
        self.alone(|github| github.issues(repo, label, creator))
    }

    fn issue_text(&self, issue: &PullRequestRef) -> Result<IssueText> {
        self.read(
            |github| github.issue_text(issue),
            || {
                Ok(Read::IssueText {
                    issue: issue.clone(),
                })
            },
        )
    }
}

impl From<Unanswered> for GitHubError {
    fn from(why: Unanswered) -> GitHubError {
        match why {
            Unanswered::Deadline(_) | Unanswered::Late(_) => {
                GitHubError::Late(why.to_string())
            }
            why => GitHubError::untold(why),
        }
    }
}

impl GitHubError {
    /// What the daemon or its answer said that is no answer of GitHub's.
    fn untold(why: impl Display) -> GitHubError {
        GitHubError::Untold(why.to_string())
    }
}
