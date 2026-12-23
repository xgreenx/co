//! The live `GitHub`: `gh` for GitHub, `git` for the local checkout, each call bounded by a deadline.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use co_core::{Command, Env, PullRequestRef, Repo, System};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::github::actions::{ActionsRun, Annotation, Issue, IssueText, Job, JobAttempt, WorkflowRun};
use crate::github::error::GitHubError;
use crate::github::graphql::{
    ActivityRaw, Answer, Batch, ChecksRaw, FILE, FileAnswer, Fragment, HeadRaw, MergeStateRaw, SettledRaw, StateRaw,
};
use crate::github::login::Login;
use crate::github::process::Run;
use crate::github::pull_request::{
    Activity, Ci, Compare, GitHubReview, Head, LinkState, ListedPr, MergeMethod, MergeMethods, MergeState, Merged,
    Note, PinState, PrFile, PrState, PullRequest, SearchHit, SearchKind, Settlement,
};
use crate::github::rest::{
    Comment, CommitName, Compared, GitCommit, Jobs, ListedFile, ListedIssue, MergeBase, MergeSettings, Pull,
    Repository, Review, RunJob, Runs, Standing, Written,
};
use crate::github::stamp::Stamp;
use crate::github::{ByPr, GitHub, Merger, Result};

/// The open issues one read of a watched label lists, newest first.
const ISSUES: usize = 100;
/// How long one `gh` or `git` call may take.
pub const DEADLINE: Duration = Duration::from_secs(20);
/// The most files GitHub's compare lists; a longer list is cut short with no page to follow.
pub const COMPARE_FILES: usize = 300;
/// The most files GitHub lists for a PR across all pages.
pub const PR_FILES: usize = 3000;
/// How many of a workflow's newest runs one read lists.
const RUNS: usize = 30;
/// origin's main as last fetched, by its full name: git reads `origin/main` as a tag or a local branch first.
pub const ORIGIN_MAIN: &str = "refs/remotes/origin/main";

/// A full commit sha.
static SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").expect("a valid pattern"));
/// Every ASCII character but letters, digits and `-._~`.
const ANY: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
/// `ANY` without `/`.
const PATH: &AsciiSet = &ANY.remove(b'/');

/// Whether `text` is a full commit sha.
pub fn is_full_sha(text: &str) -> bool {
    SHA.is_match(text)
}

/// `text` percent-encoded whole.
fn quoted(text: &str) -> String {
    utf8_percent_encode(text, ANY).to_string()
}

/// The live implementation. An open PR's file list is kept for its last base and head, since the watcher asks for it
/// every minute while the PR waits at its merge turn.
pub struct Gh {
    gh: PathBuf,
    git: PathBuf,
    env: Env,
    process: System,
    deadline: Duration,
    files: Mutex<HashMap<String, KeptFiles>>,
}

/// An open PR's paths, with the base and head they were read at.
type KeptFiles = ((String, String), Vec<String>);

/// A PR as `gh pr view` gives it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewedPr {
    url: String,
    head_ref_oid: String,
    base_ref_name: String,
    #[serde(default)]
    base_ref_oid: String,
    author: GhAuthor,
    changed_files: u64,
    state: PrState,
    #[serde(default)]
    head_ref_name: String,
}

#[derive(Debug, Deserialize)]
struct GhAuthor {
    login: Login,
    #[serde(default)]
    is_bot: bool,
}

/// A PR of [`GitHub::newest_prs`]'s list.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewestPr {
    url: String,
    author: GhAuthor,
    head_ref_oid: String,
    files: Vec<PathOnly>,
    state: PrState,
    created_at: Stamp,
    merged_at: Option<Stamp>,
}

#[derive(Debug, Deserialize)]
struct PathOnly {
    path: String,
}

impl TryFrom<NewestPr> for ListedPr {
    type Error = GitHubError;

    fn try_from(pr: NewestPr) -> Result<ListedPr> {
        Ok(ListedPr {
            reference: pr.url.parse().map_err(|_| GitHubError::Shape {
                what: "a PR".into(),
                answer: pr.url,
            })?,
            author: pr.author.login,
            head_sha: pr.head_ref_oid,
            files: pr.files.into_iter().map(|file| file.path).collect(),
            state: pr.state,
            opened: pr.created_at.0,
            merged: pr.merged_at.map(|at| at.0),
        })
    }
}

/// A PR of `gh pr list --json url,isCrossRepository`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    url: PullRequestRef,
    is_cross_repository: bool,
}

impl ViewedPr {
    /// The PR it reads as.
    fn read(self) -> Result<PullRequest> {
        let reference = self.url.parse().map_err(|_| GitHubError::Shape {
            what: "a PR".into(),
            answer: self.url,
        })?;
        Ok(PullRequest {
            reference,
            head_sha: self.head_ref_oid,
            base: self.base_ref_name,
            author: self.author.login,
            bot: self.author.is_bot,
            changed_count: self.changed_files,
            state: self.state,
            head_branch: self.head_ref_name,
            base_sha: self.base_ref_oid,
        })
    }
}

impl Gh {
    /// The `gh` and `git` at these paths, each call bounded by `DEADLINE`.
    pub fn new(gh: impl Into<PathBuf>, git: impl Into<PathBuf>) -> Self {
        Self {
            gh: gh.into(),
            git: git.into(),
            env: Env::current().real(),
            process: System::default(),
            deadline: DEADLINE,
            files: Mutex::new(HashMap::new()),
        }
    }

    /// The same, with each call bounded by `deadline` instead.
    pub fn with_deadline(self, deadline: Duration) -> Self {
        Self { deadline, ..self }
    }

    /// `program <args>` on the PATH without the company's shims, which would judge co's own calls again.
    fn command(&self, program: &Path, args: &[&str]) -> Command<'_> {
        let argv = std::iter::once(program.to_string_lossy().into_owned()).chain(args.iter().map(|a| (*a).to_owned()));
        Command::new(argv, self.deadline).env(self.env.clone())
    }

    fn gh_command(&self, args: &[&str]) -> Command<'_> {
        self.command(&self.gh, args)
    }

    fn git_command(&self, cwd: &Path, args: &[&str]) -> Command<'_> {
        self.command(&self.git, args).cwd(cwd)
    }

    /// What `gh <args>` prints; an error when it fails.
    fn api(&self, args: &[&str]) -> Result<String> {
        self.gh_command(args).answer(&self.process)
    }

    /// What `gh <args>` prints, read as JSON.
    fn api_json<T: DeserializeOwned>(&self, args: &[&str]) -> Result<T> {
        let out = self.api(args)?;
        serde_json::from_str(&out).map_err(|_| GitHubError::Shape {
            what: args.join(" "),
            answer: head(&out),
        })
    }

    /// GitHub's REST answer at `route`.
    fn rest<T: DeserializeOwned>(&self, route: &str) -> Result<T> {
        self.api_json(&["api", route])
    }

    /// Every page of GitHub's REST answer at `route`: `gh` prints them one after the other, or a list's as one list.
    fn pages<T: DeserializeOwned>(&self, route: &str) -> Result<Vec<T>> {
        let out = self.api(&["api", "--paginate", route])?;
        let pages: serde_json::Result<Vec<T>> = serde_json::Deserializer::from_str(&out).into_iter().collect();
        pages
            .ok()
            .filter(|pages| !pages.is_empty())
            .ok_or_else(|| GitHubError::Shape {
                what: route.to_owned(),
                answer: head(&out),
            })
    }

    /// Every item of the list at `route`, through all its pages.
    fn list<T: DeserializeOwned>(&self, route: &str) -> Result<Vec<T>> {
        Ok(self.pages::<Vec<T>>(route)?.into_iter().flatten().collect())
    }

    /// Every job at `route`, a run's list of them, through all its pages.
    fn jobs(&self, route: &str) -> Result<Vec<RunJob>> {
        Ok(self
            .pages::<Jobs>(route)?
            .into_iter()
            .flat_map(|page| page.jobs)
            .collect())
    }

    /// GitHub's compare of `base...head`, read as a `T`.
    fn compared<T: DeserializeOwned>(&self, repo: &str, base: &str, head: &str) -> Result<T> {
        let (base, head) = (utf8_percent_encode(base, PATH), utf8_percent_encode(head, PATH));
        self.rest(&format!("repos/{repo}/compare/{base}...{head}"))
    }

    /// What `git <args>` prints in `cwd`; an error when it fails.
    fn git(&self, cwd: &Path, args: &[&str]) -> Result<String> {
        self.git_command(cwd, args).answer(&self.process)
    }

    /// A GraphQL query's data. A field GitHub cannot resolve, such as a PR in a repo the account cannot see, is null
    /// and the rest stands: gh then exits 1 with the answer still on stdout.
    pub(crate) fn graphql<T: DeserializeOwned>(&self, query: &str, texts: &[(&str, &str)]) -> Result<T> {
        // gh keeps the last value of a repeated field, so the query goes last: no variable can stand in for it.
        let fields = texts.iter().copied().chain([("query", query)]);
        let fields: Vec<String> = fields.map(|(name, text)| format!("{name}={text}")).collect();
        let args = ["api", "graphql"].into_iter();
        let args: Vec<&str> = args.chain(fields.iter().flat_map(|field| ["-f", field])).collect();
        let command = self.gh_command(&args);
        let done = command.within(&self.process)?;
        let out = if done.stdout.is_empty() { "{}" } else { &done.stdout };
        let answer: Answer<T> = serde_json::from_str(out).map_err(|e| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr: format!("{e}: {}", head(out)),
        })?;
        answer.data.ok_or_else(|| GitHubError::Failed {
            command: "gh api graphql".into(),
            stderr: done.stderr.trim().to_owned(),
        })
    }

    /// The fragment `F` of each PR, one aliased `repository` per PR and `F::BATCH` PRs per query; none of a PR GitHub
    /// cannot resolve.
    fn pull_requests<F: Fragment>(&self, prs: &[PullRequestRef]) -> Result<ByPr<F>> {
        let mut found = ByPr::new();
        for batch in prs.chunks(F::BATCH) {
            let fields: Vec<String> = batch
                .iter()
                .enumerate()
                .map(|(i, pr)| {
                    let (owner, name) = pr.repo.as_str().split_once('/').unwrap_or((pr.repo.as_str(), ""));
                    format!(
                        "p{i}: repository(owner: {}, name: {}) {{ pullRequest(number: {}) {{ ...{} }} }}",
                        literal(owner),
                        literal(name),
                        pr.number,
                        F::NAME
                    )
                })
                .collect();
            let mut answer: Batch<F> = self.graphql(&format!("{}query {{ {} }}", F::TEXT, fields.join(" ")), &[])?;
            for (i, pr) in batch.iter().enumerate() {
                let node = answer.remove(&format!("p{i}")).flatten();
                if let Some(read) = node.and_then(|node| node.pull_request) {
                    found.insert(pr.clone(), read);
                }
            }
        }
        Ok(found)
    }

    /// The repo's open PR whose head is `branch` of the repo itself; a fork's branch of that name heads another PR.
    pub fn head_of(&self, repo: &Repo, branch: &str) -> Result<Option<PullRequestRef>> {
        let found: Vec<Listed> = self.api_json(&[
            "pr",
            "list",
            "-R",
            repo.as_str(),
            "--head",
            branch,
            "--state",
            "open",
            "--json",
            "url,isCrossRepository",
        ])?;
        Ok(found.into_iter().find(|pr| !pr.is_cross_repository).map(|pr| pr.url))
    }

    /// The head GitHub holds for the PR now.
    fn pr_head(&self, pr: &PullRequestRef) -> Result<String> {
        let route = format!("repos/{}/pulls/{}", pr.repo, pr.number);
        Ok(self.rest::<Pull>(&route)?.head.sha)
    }

    fn pin_once(&self, cwd: &Path, commit: &str) -> Result<PinState> {
        if self.commit(cwd, commit)?.as_deref() != Some(commit) {
            return Ok(PinState::Unknown);
        }
        let done = self
            .git_command(cwd, &["merge-base", "--is-ancestor", commit, ORIGIN_MAIN])
            .within(&self.process)?;
        Ok(if done.ok() {
            PinState::Merged
        } else {
            PinState::Unmerged
        })
    }

    /// The text of `files` for an open PR: one compare of its base branch with the head, or, where the compare
    /// reaches GitHub's cap, the PR's own list, read while GitHub holds the same head on both sides of it.
    fn open_files(&self, pr: &PullRequest) -> Result<Vec<PrFile>> {
        match self.compare(
            pr.reference.repo.as_str(),
            &format!("refs/heads/{}", pr.base),
            &pr.head_sha,
        ) {
            Ok(compare) => Ok(compare
                .files
                .into_iter()
                .map(|f| PrFile(f.filename, f.previous_filename))
                .collect()),
            Err(GitHubError::Capped { .. }) => {
                let files = self.pr_files(&pr.reference)?;
                let now = self.pr_head(&pr.reference)?;
                if now != pr.head_sha {
                    return Err(GitHubError::Moved {
                        url: pr.reference.to_string(),
                        head: pr.head_sha.clone(),
                        now,
                    });
                }
                Ok(files)
            }
            Err(e) => Err(e),
        }
    }
}

/// A GraphQL string literal, which JSON's string syntax is.
fn literal(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The first 200 characters of an answer, for an error.
fn head(text: &str) -> String {
    text.chars().take(200).collect()
}

impl Merger for Gh {
    fn merge(&self, pr: &PullRequestRef, sha: &str, method: MergeMethod) -> Result<()> {
        let method = match method {
            MergeMethod::Rebase => "--rebase",
            MergeMethod::Merge => "--merge",
            MergeMethod::Squash => "--squash",
        };
        self.gh_command(&["pr", "merge", &pr.to_string(), method, "--match-head-commit", sha])
            .env(self.env.clone().without_tokens())
            .answer(&self.process)?;
        Ok(())
    }
}

impl GitHub for Gh {
    fn pull_request(&self, pr: Option<&str>, repo: Option<&str>, cwd: &Path) -> Result<PullRequest> {
        let mut args = vec!["pr", "view"];
        args.extend(pr);
        if let Some(repo) = repo {
            args.extend(["--repo", repo]);
        }
        let fields = "url,headRefOid,baseRefName,baseRefOid,author,changedFiles,state,headRefName";
        args.extend(["--json", fields]);
        let out = self.gh_command(&args).cwd(cwd).answer(&self.process)?;
        let viewed: ViewedPr = serde_json::from_str(&out).map_err(|_| GitHubError::Shape {
            what: "gh pr view".into(),
            answer: head(&out),
        })?;
        viewed.read()
    }

    fn search(&self, kind: SearchKind, owners: &[&str], flags: &[&str]) -> Result<Vec<SearchHit>> {
        let kind_name = kind.to_string();
        let fields = match kind {
            SearchKind::Prs => "url,title,author,createdAt,updatedAt,labels,assignees,isDraft",
            SearchKind::Issues => "url,title,author,createdAt,updatedAt,labels,assignees",
        };
        let owners: Vec<String> = owners.iter().map(|o| format!("--owner={o}")).collect();
        let mut args = vec![
            "search", &kind_name, "--state", "open", "--limit", "100", "--json", fields,
        ];
        args.extend(flags);
        args.extend(owners.iter().map(String::as_str));
        self.api_json(&args)
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<ByPr<Activity>> {
        Ok(self
            .pull_requests::<ActivityRaw>(prs)?
            .into_iter()
            .map(|(pr, raw)| (pr, raw.into()))
            .collect())
    }

    fn checks(&self, prs: &[PullRequestRef]) -> Result<ByPr<Ci>> {
        Ok(self
            .pull_requests::<ChecksRaw>(prs)?
            .into_iter()
            .filter_map(|(pr, raw)| Some((pr, Ci::of(raw)?)))
            .collect())
    }

    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<ByPr<MergeState>> {
        let mut found = ByPr::new();
        for (pr, raw) in self.pull_requests::<MergeStateRaw>(prs)? {
            let into_default = raw.base_ref_name == raw.base_repository.default_branch_ref.name;
            let stacked_on = if raw.state != PrState::Open || into_default {
                None
            } else {
                self.head_of(&pr.repo, &raw.base_ref_name)?
            };
            let state = MergeState {
                status: raw.merge_state_status,
                decision: raw.review_decision,
                rebaseable: raw.can_be_rebased,
                state: raw.state,
                stacked_on,
                into_default,
            };
            found.insert(pr, state);
        }
        Ok(found)
    }

    fn heads(&self, prs: &[PullRequestRef]) -> Result<ByPr<Head>> {
        Ok(self
            .pull_requests::<HeadRaw>(prs)?
            .into_iter()
            .map(|(pr, raw)| (pr, raw.into()))
            .collect())
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<ByPr<PrState>> {
        Ok(self
            .links(prs)?
            .into_iter()
            .map(|(pr, link)| (pr, link.state))
            .collect())
    }

    fn links(&self, prs: &[PullRequestRef]) -> Result<ByPr<LinkState>> {
        Ok(self
            .pull_requests::<StateRaw>(prs)?
            .into_iter()
            .map(|(pr, raw)| (pr, raw.into()))
            .collect())
    }

    fn settlements(&self, prs: &[PullRequestRef]) -> Result<ByPr<Settlement>> {
        Ok(self
            .pull_requests::<SettledRaw>(prs)?
            .into_iter()
            .map(|(pr, raw)| (pr, raw.into()))
            .collect())
    }

    /// Every path the PR changes at `pr.head_sha`, with the old path of each rename. An open PR's come from one
    /// compare of its base branch with that commit, since a push may move the PR's own list; GitHub resolves a short
    /// name to a tag first, so the base is named as its branch. Where that compare reaches GitHub's cap of 300 files,
    /// the PR's own list is read instead, and holds only while GitHub's head is `pr.head_sha` after it. A merged PR's
    /// own list is final and is read instead: after a merge commit the base holds the head, and that compare lists
    /// nothing; its length must be the count read with the head.
    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>> {
        let heads = (pr.base_sha.clone(), pr.head_sha.clone());
        let url = pr.reference.to_string();
        let open = pr.state != PrState::Merged;
        if open && !pr.base_sha.is_empty() {
            let kept = self.files.lock().unwrap_or_else(|p| p.into_inner());
            if let Some((at, paths)) = kept.get(&url)
                && *at == heads
            {
                return Ok(paths.clone());
            }
        }
        let files = if open {
            self.open_files(pr)?
        } else {
            self.pr_files(&pr.reference)?
        };
        if !open && files.len() as u64 != pr.changed_count {
            return Err(GitHubError::Miscounted {
                url,
                head: pr.head_sha.clone(),
                counted: pr.changed_count,
                source_list: "its merged file list".into(),
                listed: files.len(),
            });
        }
        let paths: Vec<String> = files
            .into_iter()
            .flat_map(|PrFile(path, old)| std::iter::once(path).chain(old))
            .collect();
        if open && !pr.base_sha.is_empty() {
            self.files
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(url, (heads, paths.clone()));
        }
        Ok(paths)
    }

    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<PrFile>> {
        let route = format!("repos/{}/pulls/{}/files?per_page=100", pr.repo, pr.number);
        let files: Vec<ListedFile> = self.list(&route)?;
        if files.len() >= PR_FILES {
            return Err(GitHubError::Capped {
                what: pr.to_string(),
                listed: files.len(),
                cap: PR_FILES,
            });
        }
        Ok(files.into_iter().map(PrFile::from).collect())
    }

    fn parents(&self, repo: &str, sha: &str) -> Result<Vec<String>> {
        let commit: GitCommit = self.rest(&format!("repos/{repo}/git/commits/{sha}"))?;
        Ok(commit.parents.into_iter().map(|parent| parent.sha).collect())
    }

    fn tree(&self, repo: &str, sha: &str) -> Result<String> {
        let commit: GitCommit = self.rest(&format!("repos/{repo}/git/commits/{sha}"))?;
        Ok(commit.tree.sha)
    }

    fn merged_with(&self, repo: &str, sha: &str) -> Result<Vec<Merged>> {
        let prs: Vec<Pull> = self.list(&format!("repos/{repo}/commits/{sha}/pulls?per_page=100"))?;
        Ok(prs.into_iter().filter_map(Pull::merged).collect())
    }

    fn compare(&self, repo: &str, base: &str, head: &str) -> Result<Compare> {
        let compare: Compare = self.compared::<Compared>(repo, base, head)?.into();
        if compare.files.len() >= COMPARE_FILES {
            return Err(GitHubError::Capped {
                what: format!("{repo}'s compare of {base} with {head}"),
                listed: compare.files.len(),
                cap: COMPARE_FILES,
            });
        }
        Ok(compare)
    }

    fn contains(&self, repo: &str, ancestor: &str, head: &str) -> Result<bool> {
        let standing: Standing = self.compared(repo, ancestor, head)?;
        Ok(matches!(standing.status.as_str(), "ahead" | "identical"))
    }

    fn merge_base(&self, repo: &str, base: &str, head: &str) -> Result<String> {
        let shared: MergeBase = self.compared(repo, base, head)?;
        Ok(shared.merge_base_commit.sha)
    }

    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<String>> {
        let commits: Vec<CommitName> =
            self.list(&format!("repos/{}/pulls/{}/commits?per_page=100", pr.repo, pr.number))?;
        Ok(commits.into_iter().map(|commit| commit.sha).collect())
    }

    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>> {
        let reviews: Vec<Review> = self.list(&format!("repos/{}/pulls/{}/reviews", pr.repo, pr.number))?;
        Ok(reviews.into_iter().map(GitHubReview::from).collect())
    }

    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>> {
        let comments: Vec<Comment> = self.list(&format!("repos/{}/issues/{}/comments", pr.repo, pr.number))?;
        Ok(comments.into_iter().map(Note::from).collect())
    }

    fn pr_text(&self, pr: &PullRequestRef) -> Result<String> {
        let (issue, pull) = (
            format!("repos/{}/issues/{}", pr.repo, pr.number),
            format!("repos/{}/pulls/{}", pr.repo, pr.number),
        );
        let head: Pull = self.rest(&pull)?;
        let change = self.api(&["api", "-H", "Accept: application/vnd.github.diff", &pull])?;
        let mut texts = vec![head.title, head.body.unwrap_or_default(), change];
        for route in [
            format!("{issue}/comments"),
            format!("{pull}/reviews"),
            format!("{pull}/comments"),
        ] {
            texts.extend(self.list::<Written>(&route)?.into_iter().filter_map(Written::ours));
        }
        Ok(texts.join("\n"))
    }

    fn merge_methods(&self, repo: &str) -> Result<MergeMethods> {
        Ok(self.rest::<MergeSettings>(&format!("repos/{repo}"))?.into())
    }

    fn commit(&self, cwd: &Path, rev: &str) -> Result<Option<String>> {
        let named = format!("{rev}^{{commit}}");
        let done = self
            .git_command(cwd, &["rev-parse", "--verify", "--quiet", &named])
            .within(&self.process)?;
        Ok(done.ok().then(|| done.stdout.trim().to_owned()))
    }

    /// Checked in the clone, then once more after fetching main, so a commit merged since the last fetch counts and a
    /// branch head never does.
    fn pin_state(&self, cwd: &Path, commit: &str) -> Result<PinState> {
        let state = self.pin_once(cwd, commit)?;
        if state == PinState::Merged {
            return Ok(state);
        }
        let fetched = self
            .git_command(cwd, &["fetch", "--quiet", "origin", "refs/heads/main"])
            .within(&self.process)?;
        if !fetched.ok() {
            return Err(GitHubError::Failed {
                command: format!("git fetch origin main in {}", cwd.display()),
                stderr: fetched.stderr.trim().to_owned(),
            });
        }
        self.pin_once(cwd, commit)
    }

    fn current_branch(&self, cwd: &Path) -> Result<String> {
        Ok(self.git(cwd, &["branch", "--show-current"])?.trim().to_owned())
    }

    fn repo_default_branch(&self, repo: &str) -> Result<String> {
        Ok(self.rest::<Repository>(&format!("repos/{repo}"))?.default_branch)
    }

    fn head_runs(&self, repo: &str, sha: &str) -> Result<Vec<ActionsRun>> {
        let pages: Vec<Runs> = self.pages(&format!("repos/{repo}/actions/runs?head_sha={sha}&per_page=100"))?;
        let runs = pages.into_iter().flat_map(|page| page.workflow_runs);
        Ok(runs.map(ActionsRun::from).collect())
    }

    fn run_jobs(&self, repo: &str, run: u64) -> Result<Vec<Job>> {
        let jobs = self.jobs(&format!("repos/{repo}/actions/runs/{run}/jobs"))?;
        Ok(jobs.into_iter().map(Job::from).collect())
    }

    fn job_attempts(&self, repo: &str, run: u64) -> Result<Vec<JobAttempt>> {
        let jobs = self.jobs(&format!("repos/{repo}/actions/runs/{run}/jobs?filter=all&per_page=100"))?;
        Ok(jobs.into_iter().map(JobAttempt::from).collect())
    }

    fn job_log(&self, repo: &str, job: u64) -> Result<String> {
        self.api(&["api", &format!("repos/{repo}/actions/jobs/{job}/logs")])
    }

    fn runs(&self, repo: &str, workflow: &str, event: &str, branch: Option<&str>) -> Result<Vec<WorkflowRun>> {
        let mut route = format!(
            "repos/{repo}/actions/workflows/{}/runs?event={}",
            quoted(workflow),
            quoted(event)
        );
        if let Some(branch) = branch.filter(|b| !b.is_empty()) {
            route.push_str(&format!("&branch={}", quoted(branch)));
        }
        route.push_str(&format!("&per_page={RUNS}"));
        let page: Runs = self.rest(&route)?;
        Ok(page.workflow_runs.into_iter().map(|run| run.of(workflow)).collect())
    }

    /// A job's id is its check run's.
    fn annotations(&self, repo: &str, check_run: u64) -> Result<Vec<Annotation>> {
        self.rest(&format!("repos/{repo}/check-runs/{check_run}/annotations?per_page=100"))
    }

    /// GitHub answers null both for a commit without the file and for a ref it cannot resolve, so the commit is asked
    /// too.
    fn file_text(&self, repo: &str, path: &str, git_ref: &str) -> Result<Option<String>> {
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let at = format!("{git_ref}:{path}");
        let texts = [("owner", owner), ("name", name), ("ref", git_ref), ("at", &at)];
        let answer: FileAnswer = self.graphql(FILE, &texts)?;
        let found = answer
            .repository
            .ok_or_else(|| GitHubError::Unreadable { repo: repo.to_owned() })?;
        if found.commit.is_none() {
            return Err(GitHubError::NoRef {
                repo: repo.to_owned(),
                refs: git_ref.to_owned(),
            });
        }
        found
            .file
            .map(|blob| {
                blob.text.ok_or_else(|| GitHubError::NoText {
                    repo: repo.to_owned(),
                    path: path.to_owned(),
                })
            })
            .transpose()
    }

    /// A pull request with the label is left out.
    fn issues(&self, repo: &str, label: &str, creator: &str) -> Result<Vec<Issue>> {
        let route = format!(
            "repos/{repo}/issues?state=open&labels={}&creator={}&per_page={ISSUES}",
            quoted(label),
            quoted(creator)
        );
        let mut issues: Vec<ListedIssue> = self.rest(&route)?;
        issues.retain(|issue| !issue.is_pr());
        if let Some(other) = issues.iter().find(|issue| !issue.of(repo)) {
            return Err(GitHubError::Shape {
                what: format!("the {label} issues of {repo}"),
                answer: format!("{other:?}"),
            });
        }
        Ok(issues.into_iter().map(Issue::from).collect())
    }

    fn issue_text(&self, issue: &PullRequestRef) -> Result<IssueText> {
        self.rest(&format!("repos/{}/issues/{}", issue.repo, issue.number))
    }

    fn job_steps(&self, repo: &str, job: u64) -> Result<BTreeMap<String, String>> {
        let steps = self.rest::<RunJob>(&format!("repos/{repo}/actions/jobs/{job}"))?.steps;
        let mut named = BTreeMap::new();
        for step in steps {
            if named.contains_key(&step.name) {
                return Err(GitHubError::Shape {
                    what: format!("the steps of job {job} in {repo}"),
                    answer: format!("two steps named {}", step.name),
                });
            }
            named.insert(step.name, step.conclusion.unwrap_or_default());
        }
        Ok(named)
    }

    /// `gh pr list --app` would search, and a search of a repo the account cannot reach answers an empty list.
    fn newest_prs(&self, repo: &str) -> Result<Vec<ListedPr>> {
        let fields = "url,author,headRefOid,files,state,createdAt,mergedAt";
        let found: Vec<NewestPr> = self.api_json(&[
            "pr", "list", "-R", repo, "--state", "all", "--limit", "100", "--json", fields,
        ])?;
        found.into_iter().map(ListedPr::try_from).collect()
    }
}
