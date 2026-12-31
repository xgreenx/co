//! GitHub's reads and writes through `gh`, and those of the App over connections where a [`gh::Gh`] has them: pull requests, checks, merge states and files. `Gh`
//! answers `GitHub` live, a test double from maps; a local checkout has its own trait in [`checkout`].

pub mod actions;
pub mod acts;
pub mod again;
pub mod answers;
pub(crate) mod api;
mod asks;
pub mod beside;
pub mod blocked;
pub mod by_daemon;
pub mod checkout;
pub mod commit;
pub(crate) mod company_approval;
pub mod connection;
pub(crate) mod copied;
pub mod counts;
pub mod error;
pub mod forks;
pub mod gate;
pub mod gh;
mod graphql;
mod held;
mod listed;
pub mod login;
pub mod login_file;
pub mod merging;
pub mod mirror;
pub mod object;
pub mod pause;
pub(crate) mod process;
pub mod pull_request;
mod rate;
pub mod reader;
pub mod record;
pub(crate) mod rest;
mod stamp;
pub mod state;
pub mod touched;
pub mod work;

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    path::Path,
    slice,
};

use co_core::{
    PrState,
    PullRequestRef,
    ReleaseRef,
    Repo,
    RunRef,
    Sha,
};

use crate::github::{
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
    error::GitHubError,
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

/// A result of a GitHub or git read.
pub type Result<T, E = GitHubError> = std::result::Result<T, E>;

/// Each PR's answer.
pub type ByPr<T> = BTreeMap<PullRequestRef, T>;

/// How many commits one query of [`GitHub::known`] and [`GitHub::carriers`] asks about.
pub const MOST_KNOWN: usize = 100;

/// GitHub's pull requests, repositories, checks and runs. Each read answers now; an
/// open PR's file list may be kept for its last base and head. A read of many PRs fails where none of them was read.
pub trait GitHub: Sync {
    /// The PR `pr` names (a link, a number, a branch, or the checkout's own where None), in `repo` where named.
    fn pull_request(
        &self,
        pr: Option<&str>,
        repo: Option<&Repo>,
        cwd: &Path,
    ) -> Result<PullRequest>;
    /// Open PRs or issues on `owners` that match `flags`, as `gh search` lists them; at most 100.
    fn search(
        &self,
        kind: SearchKind,
        owners: &[&str],
        flags: &[&str],
    ) -> Result<Vec<SearchHit>>;
    /// Each PR's newest commits, comments and reviews.
    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>>;
    /// Everybody who touched `pr`. An error where GitHub lists only some of them.
    fn touched(&self, pr: &PullRequestRef) -> Result<Touched>;
    /// What GitHub itself records of `pr`'s head: whose pushes made its branch, and which app's checks ran there.
    fn head_record(&self, pr: &PullRequestRef) -> Result<HeadRecord>;
    /// How CI stands on each PR's head; a PR with no commit is left out.
    fn checks(&self, prs: &[PullRequestRef]) -> Result<Answers<Ci>>;
    /// Each PR's merge state.
    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<Answers<MergeState>>;
    /// Each PR's head commit and size, its state and opener, and whose review it asks.
    fn heads(&self, prs: &[PullRequestRef]) -> Result<Answers<Head>>;
    /// The first of `prs` that comes from a stranger's fork. One that GitHub does not show counts as such: its commits may
    /// stand under its ref all the same.
    fn stranger_s(&self, prs: &[PullRequestRef]) -> Result<Option<PullRequestRef>> {
        let heads = self.heads(prs)?.whole()?;
        let is_theirs = |pr: &&PullRequestRef| {
            let head = heads.get(*pr);
            head.is_none_or(|head| head.fork && !head.author.opened_by_us())
        };
        Ok(prs.iter().find(is_theirs).cloned())
    }
    /// Each PR's state.
    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>>;
    /// The base branch of each PR with the commit GitHub compares it with, and its head with that commit's parents; a PR
    /// with no commit is left out.
    fn tips(&self, prs: &[PullRequestRef]) -> Result<Answers<Tips>>;
    /// Every path each PR changes, with the old path of each rename; none of a PR whose files take a question of their
    /// own ([`GitHub::whole_files`]): it renames one, or changes more than one answer lists.
    fn changed_paths(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<Option<Vec<String>>>>;
    /// Each PR as one answer shows it; one that GitHub does not show, or that has no commit, is left out.
    fn looks(&self, prs: &[PullRequestRef]) -> Result<Answers<Look>>;
    /// How each PR merged or closed.
    fn settlements(&self, prs: &[PullRequestRef]) -> Result<Answers<Settlement>>;
    /// Every path the PR changes at its head, with the old path of each rename.
    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>>;
    /// Each file the PR changes. Where no copy tells them, GitHub's list, at most 3000; one at that cap is an error.
    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<FileDiff>>;
    /// The PR's own file list; none where GitHub may have cut it short.
    fn whole_files(&self, pr: &PullRequestRef) -> Result<Option<Vec<FileDiff>>> {
        match self.pr_files(pr) {
            Err(GitHubError::Capped { .. }) => Ok(None),
            read => read.map(Some),
        }
    }
    /// A commit's parents, first parent first.
    fn parents(&self, repo: &Repo, sha: &Sha) -> Result<Vec<Sha>>;
    /// The compare of `base...head`: of two commits from a copy, where there is one. Else GitHub's; a file list at its cap
    /// is an error.
    fn compare(&self, repo: &Repo, base: &str, head: &str) -> Result<Compare>;
    /// The same with every file and every patch, where a copy of the repository can be asked; else GitHub's own.
    fn whole_compare(&self, repo: &Repo, base: &Sha, head: &Sha) -> Result<Compare> {
        self.compare(repo, base.as_str(), head.as_str())
    }
    /// Those of `commits` that GitHub holds for `repo`: also what stands in a fork alone, and what a later push or a closed
    /// PR left behind. [`MOST_KNOWN`] are asked about at a time; one that it does not tell is an error.
    fn known(&self, repo: &Repo, commits: &BTreeSet<Sha>) -> Result<BTreeSet<Sha>>;
    /// The same ones, each with the open and merged PRs of `repo` that it belongs to, 20 at most. GitHub names none for what a
    /// closed one or a later push left behind.
    fn carriers(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeMap<Sha, Vec<Carrier>>>;
    /// Whether `head`'s history holds commit `ancestor`.
    fn contains(&self, repo: &Repo, ancestor: &Sha, head: &str) -> Result<bool>;
    /// How many commits `head` has that `base` lacks.
    fn ahead(&self, repo: &Repo, base: &Sha, head: &str) -> Result<u64>;
    /// The newest commit `base` and `head` share, as GitHub's compare names it.
    fn merge_base(&self, repo: &Repo, base: &str, head: &str) -> Result<Sha>;
    /// The PR's commits, oldest first, 250 at most: of more, a copy tells an error, and GitHub lists the first of them.
    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<Sha>>;
    /// The other merged PRs of its repository that the PR's last 100 commits belong to.
    fn merged_below(&self, pr: &PullRequestRef) -> Result<Vec<Merged>>;
    /// The PR's GitHub reviews, oldest first.
    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>>;
    /// The comments on the PR's conversation, oldest first.
    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>>;
    /// The comments on lines of the PR's change, oldest first, whoever wrote them.
    fn inline(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>>;
    /// What people of the repository wrote on the PR, oldest first: comments, reviews and what those say of single lines. None of
    /// the company's own, and no commit. The lines are read only where a person gave a review.
    fn spoken(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>> {
        let mut written = self.written(pr)?;
        written.retain(|one| one.note.asks());
        Ok(written)
    }
    /// The same with what the company and everybody else wrote there.
    fn written(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>> {
        let read = self.activity(slice::from_ref(pr))?.whole()?;
        // The activity holds the newest hundred alone, and anybody could write a person's words out of it: it names the edits
        // of reviews and nothing else.
        let mut all = self.conversation(pr)?;
        all.extend(self.reviews(pr)?.into_iter().filter_map(|one| one.note(pr)));
        let all = match read.into_values().next() {
            Some(activity) => activity.in_conversation(all).notes,
            None => all,
        };
        let mut written: Vec<Spoken> = all
            .into_iter()
            .map(|note| Spoken {
                review: PostId::review(&note.url),
                at_line: None,
                note,
            })
            .collect();
        if written
            .iter()
            .any(|one| one.review.is_some() && one.note.asks())
        {
            written.extend(self.inline(pr)?);
        }
        // A review without words of its own says only what stands at its lines.
        written.retain(|one| !one.note.text.trim().is_empty());
        written.sort_by_key(|one| one.note.at);
        Ok(written)
    }
    /// Whether one of the repository's own people or our App wrote `posted` on `pr`, as GitHub tells this account.
    fn by_insider(&self, pr: &PullRequestRef, posted: PostId) -> Result<bool>;
    /// The texts of the PR by who wrote them: its title, description and change, which are its opener's, and the reviews
    /// and comments, the inline ones too.
    fn pr_text(&self, pr: &PullRequestRef) -> Result<PrText>;
    /// The repo's default branch on GitHub.
    fn repo_default_branch(&self, repo: &Repo) -> Result<String>;
    /// Whether a ruleset or a branch protection guards `branch` of `repo`, a branch not made yet too where a ruleset
    /// names it.
    fn guarded(&self, repo: &Repo, branch: &str) -> Result<bool>;
    /// The open PR whose head is `branch` of `repo` itself; none where no such PR is open.
    fn open_pr(&self, repo: &Repo, branch: &str) -> Result<Option<PullRequestRef>>;
    /// Every workflow run Actions made for a commit, each at its latest attempt.
    fn head_runs(&self, repo: &Repo, sha: &Sha) -> Result<Vec<ActionsRun>>;
    /// Whether a run waits for a person's approval, who approved or rejected it, and how it ended.
    fn run_stand(&self, run: &RunRef) -> Result<RunStand>;
    /// The id of each job of a run's latest attempt, which is its check run's.
    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<u64>>;
    /// Every attempt at every job of a run.
    fn job_attempts(&self, repo: &Repo, run: u64) -> Result<Vec<JobAttempt>>;
    /// A job's log, each line led by its timestamp.
    fn job_log(&self, repo: &Repo, job: u64) -> Result<String>;
    /// The newest runs of a workflow file that `event` started, on `branch` where named, newest first.
    fn runs(
        &self,
        repo: &Repo,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>>;
    /// The newest runs of a workflow file by which the merge queue before `branch` tested a group of pull requests, newest
    /// first. The commit of a group that failed or was taken out never comes to the branch.
    fn queued_runs(
        &self,
        repo: &Repo,
        workflow: &str,
        branch: &str,
    ) -> Result<Vec<WorkflowRun>>;
    /// The newest runs of a workflow file that test `branch`, the main one of `repo`: those that a push or a schedule started
    /// there, and those of its merge queue whose commit came there. The run of the newest commit is first, and of two of one
    /// commit the later one: a schedule tests an older commit after a queue began with the next. No pull request's run is
    /// among them, as a fork may call its branch the same.
    fn main_runs(
        &self,
        repo: &Repo,
        workflow: &str,
        branch: &str,
    ) -> Result<Vec<WorkflowRun>> {
        let mut runs = self.runs(repo, workflow, "push", Some(branch))?;
        let scheduled = self.runs(repo, workflow, "schedule", Some(branch))?;
        let mut queued = self.queued_runs(repo, workflow, branch)?;
        // Pushes alone run in the order of their commits.
        let landed = match scheduled.is_empty() && queued.is_empty() {
            true => Vec::new(),
            false => self.merged(repo, &format!("refs/heads/{branch}"), None)?,
        };
        let places: HashMap<Sha, usize> = landed
            .into_iter()
            .enumerate()
            .map(|(place, landed)| (landed.commit, place))
            .collect();
        queued.retain(|run| places.contains_key(&run.head));
        runs.extend(scheduled);
        runs.extend(queued);
        runs.sort_by_key(|run| {
            let place = places.get(&run.head).copied();
            (place.unwrap_or(usize::MAX), Reverse(run.id))
        });
        Ok(runs)
    }
    /// The run `run` of the file `workflow`, at its latest attempt.
    fn workflow_run(&self, run: &RunRef, workflow: &str) -> Result<WorkflowRun>;
    /// The newest commits of a branch from `head`, one of them or the branch's full name, back to before `after`, newest
    /// first, at most 100.
    fn merged(&self, repo: &Repo, head: &str, after: Option<&Sha>)
    -> Result<Vec<Landed>>;
    /// The newest pull requests of `repo` that the account `author` opened, in any state, up to [`Opened::MOST`].
    fn opened_by(&self, repo: &Repo, author: &str) -> Result<Vec<Opened>>;
    /// How each check of the branch `branch` last ended, at the newest of its own commits that the check says something
    /// of, among the last 50 behind its tip. One that says nothing of them is left out.
    fn branch_checks(&self, repo: &Repo, branch: &str) -> Result<BranchChecks>;
    /// The open and merged pull requests of `repo` that changed last, up to a hundred.
    fn newest(&self, repo: &Repo) -> Result<Vec<Headline>>;
    /// The repositories of the account `owner` that are not archived, up to a hundred, the one pushed to last first.
    fn repositories(&self, owner: &str) -> Result<Vec<Repo>>;
    /// The open pull requests of `repo`, up to a hundred, the one that changed last first.
    fn open_pulls(&self, repo: &Repo) -> Result<Vec<OpenPull>>;
    /// The heads of the open pull requests of each of `repos`, up to a hundred of each, or why GitHub did not tell them: one
    /// question for all repositories of an account.
    fn open_heads(&self, repos: &[Repo]) -> BTreeMap<Repo, Result<Vec<OpenHead>>>;
    /// The annotations of a check run.
    fn annotations(&self, repo: &Repo, check_run: u64) -> Result<Vec<Annotation>>;
    /// The text of each file of `paths` at a ref, by its path; None where the ref's commit has no such file.
    fn file_texts(
        &self,
        repo: &Repo,
        paths: &[&str],
        git_ref: &str,
    ) -> Result<HashMap<String, Option<String>>>;
    /// The same of one file.
    fn file_text(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<String>> {
        Ok(self
            .file_texts(repo, &[path], git_ref)?
            .remove(path)
            .flatten())
    }
    /// Whether a release is out; an error where GitHub does not show its repository.
    fn published(&self, release: &ReleaseRef) -> Result<bool>;
    /// An error unless a record that GitHub signed says that `workflow`, a file of the main branch of the repository of
    /// `commit`, built the program at `file` of `commit`, on a machine of GitHub's.
    fn built(&self, file: &Path, commit: &Commit, workflow: &str) -> Result<()>;

    /// The newest open issues with a label that one account opened, newest first.
    fn issues(&self, repo: &Repo, label: &str, creator: &str) -> Result<Vec<Issue>>;

    /// What stands in the issue at `issue`, whose number a pull request could have.
    fn issue_text(&self, issue: &PullRequestRef) -> Result<IssueText>;
}
