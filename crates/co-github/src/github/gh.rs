//! The live `GitHub`: `gh`, each call bounded by a deadline.

#[cfg(feature = "test-helpers")]
use std::time::Duration;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    os::fd::BorrowedFd,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_core::{
    Clock as _,
    Conclusion,
    PrState,
    PullRequestRef,
    ReleaseRef,
    Repo,
    RunRef,
    ScopedAnswer,
    Sha,
    SystemClock,
    UrlWord,
    Whole as _,
};
use serde::{
    Serialize,
    de::IgnoredAny,
};

use crate::{
    carry::TellsCompares,
    github::{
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
        answers::{
            Answers,
            Unread,
        },
        api::{
            AT_ONCE,
            Api,
        },
        beside::Beside as _,
        commit::Commit,
        connection::Connections,
        counts::{
            Counts,
            Payer,
        },
        error::GitHubError,
        graphql::{
            ActivityRaw,
            BRANCH_CHECKS,
            BranchChecksRaw,
            ChecksRaw,
            FilesAt,
            HeadRaw,
            HistoryAt,
            InRepository,
            LookRaw,
            MERGED,
            MergeStateRaw,
            MergedBelowRaw,
            NEWEST,
            NewestRaw,
            OPEN,
            OpenRaw,
            OwnerRaw,
            RELEASE,
            REPOSITORIES,
            ReleaseAt,
            SQUASH,
            SettledRaw,
            SquashAt,
            Squashed,
            StateRaw,
            TipsRaw,
        },
        held::{
            Ends,
            Uncopied,
            in_parts,
        },
        listed::ViewedPr,
        pause::Pauses,
        process::{
            Run,
            Tool,
        },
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
            WrittenBy,
        },
        reader::{
            AppLogin,
            ReadTokens,
        },
        record::HeadRecord,
        rest::{
            self,
            Ahead,
            Approval,
            Branch,
            BranchRule,
            Comment,
            Inline,
            Listed,
            ListedIssue,
            MergeBase,
            Pull,
            Pulled,
            Repository,
            Review,
            Runs,
            Side,
            Standing,
            Visibility,
            Written,
        },
        touched::{
            COMMITS,
            CommitsAt,
            Touched,
            TouchedRaw,
        },
    },
    mains::MainRow,
};

/// The open issues one read of a watched label lists, newest first.
const ISSUES: usize = 100;
/// The most files GitHub's compare lists; a longer list is cut short with no page to follow.
pub const COMPARE_FILES: usize = 300;
/// The most files GitHub lists for a PR across all pages.
pub const PR_FILES: usize = 3000;
/// How many of a workflow's newest runs one read lists.
const RUNS: usize = 30;

/// The live implementation. An open PR's file list is kept for its last base and head, since the watcher asks for it
/// every minute while the PR waits at its merge turn.
pub struct Gh {
    pub(crate) api: Api,
    files: Mutex<HashMap<String, KeptFiles>>,
    /// The copies of the repositories; none where GitHub alone is asked.
    pub(crate) copies: Option<Arc<dyn TellsCompares>>,
    /// Who keeps how the checks of each head stand; none where GitHub is asked each time.
    checked: Option<Arc<dyn TellsChecks>>,
    /// What tests each main branch, asked at each look.
    mains: Box<dyn Fn() -> Vec<MainRow> + Send + Sync>,
}

/// Who tells how the checks at the heads of pull requests stand in place of GitHub.
pub trait TellsChecks: Send + Sync {
    /// How those of each of `prs` stand; none where it can't tell yet, and GitHub is asked.
    fn checks(&self, prs: &[PullRequestRef]) -> Option<Result<Answers<Ci>>>;
}

/// An open PR's paths, with the base and head they were read at.
type KeptFiles = ((Sha, Sha), Vec<String>);

/// On whose account a write goes to GitHub, and under which lock.
#[derive(Clone, Copy)]
pub(crate) struct Sign<'a> {
    /// The App on the account it writes to; none for the owner's stored login.
    pub(crate) app: Option<&'a AppLogin>,
    /// The act's lock, held until the write has ended.
    pub(crate) lock: BorrowedFd<'a>,
}

impl Gh {
    /// The `gh` at this path, each call bounded by `DEADLINE`.
    pub fn new(gh: impl Into<PathBuf>) -> Self {
        Self {
            api: Api {
                tool: Tool::gh(gh),
                pauses: Pauses::default(),
                counts: Counts::default(),
                tokens: None,
                reserve: false,
                app_alone: false,
                connections: None,
                heads: false,
            },
            files: Mutex::new(HashMap::new()),
            copies: None,
            checked: None,
            mains: Box::new(Vec::new),
        }
    }

    /// The same, with each call bounded by `deadline` instead.
    #[cfg(feature = "test-helpers")]
    pub fn with_deadline(self, deadline: Duration) -> Self {
        Self {
            api: Api {
                tool: self.api.tool.with_deadline(deadline),
                ..self.api
            },
            ..self
        }
    }

    /// The same, asking nothing for `pause` instead of a minute after GitHub refuses a call for a rate limit.
    #[cfg(feature = "test-helpers")]
    pub fn with_pause(self, pause: Duration) -> Self {
        Self {
            api: Api {
                pauses: Pauses::of(pause),
                ..self.api
            },
            ..self
        }
    }

    /// The same, each read the App may make run with its token from `tokens`, on GitHub's count of its calls.
    pub fn reading_with(self, tokens: impl ReadTokens + 'static) -> Self {
        Self {
            api: Api {
                tokens: Some(Box::new(tokens)),
                ..self.api
            },
            ..self
        }
    }

    /// The same, the App's reads carried by `connections` in place of a program for each.
    pub fn over(self, connections: Connections) -> Self {
        Self {
            api: Api {
                connections: Some(connections),
                ..self.api
            },
            ..self
        }
    }

    /// The same, hearing the limits from the head of each answer that `gh` carries too, for [`Counts::told`].
    pub fn hearing_limits(self) -> Self {
        Self {
            api: Api {
                heads: true,
                ..self.api
            },
            ..self
        }
    }

    /// The same, asking `copies` for what git itself holds of a repository ([`ReadTokens::copies`]).
    pub fn copied_in(self, copies: Arc<dyn TellsCompares>) -> Self {
        Self {
            copies: Some(copies),
            ..self
        }
    }

    /// The same, asking `checked` how the checks of a head stand; a write asks GitHub all the same.
    pub fn checked_by(self, checked: Arc<dyn TellsChecks>) -> Self {
        Self {
            checked: Some(checked),
            ..self
        }
    }

    /// The same, counting its calls in `counts`.
    pub fn counted_in(self, counts: Counts) -> Self {
        Self {
            api: Api { counts, ..self.api },
            ..self
        }
    }

    /// The same, a head counting as tested only once each job that `mains` names then for its base branch has run there, and
    /// passing by the checks that they require for it.
    pub fn testing_by(
        self,
        mains: impl Fn() -> Vec<MainRow> + Send + Sync + 'static,
    ) -> Self {
        Self {
            mains: Box::new(mains),
            ..self
        }
    }

    /// How the checks at the heads of `prs` stand at GitHub now, whatever is kept of them: for a write that rests on them.
    pub(crate) fn checks_now(&self, prs: &[PullRequestRef]) -> Result<Answers<Ci>> {
        let (mut read, mut unread) = self.api.pull_requests::<ChecksRaw>(prs)?.apart();
        let untold = read.extract_if(.., |_, raw| !raw.tells_all());
        let untold: Vec<PullRequestRef> = untold.map(|(pr, _)| pr).collect();
        unread.extend(Unread::all(&untold, GitHubError::Unasked));
        let failed: Vec<&str> = read.values().flat_map(ChecksRaw::failed_runs).collect();
        let unstarted = match self.api.holder().unstarted(&failed) {
            Ok(unstarted) => unstarted,
            // A read of its own, on the login `gh` holds: a request without a failed run needs none of it.
            Err(error) => {
                let told = read.extract_if(.., |_, raw| {
                    ChecksRaw::failed_runs(raw).next().is_some()
                });
                let red: Vec<PullRequestRef> = told.map(|(pr, _)| pr).collect();
                if read.is_empty() {
                    return Err(error);
                }
                unread.extend(Unread::all(&red, error));
                HashMap::new()
            }
        };
        let now = SystemClock.now().into();
        Ok(Answers::new(read, unread).map(|pr, raw| {
            let settled = raw.based_on_default();
            let ci = Ci::of(raw, &unstarted, now)?;
            Some(if settled {
                self.as_set(&pr.repo, ci)
            } else {
                ci
            })
        }))
    }

    /// The same, reading on the login `gh` holds once the App's limit is used up: for a verdict and a merge, which
    /// wait for no limit.
    pub fn with_reserve(self) -> Self {
        Self {
            api: Api {
                reserve: true,
                ..self.api
            },
            ..self
        }
    }

    /// The same, reading as the App alone: [`GitHubError::OwnersLogin`] for what takes the login `gh` holds.
    pub fn app_alone(self) -> Self {
        Self {
            api: Api {
                app_alone: true,
                ..self.api
            },
            ..self
        }
    }

    /// `ci` of a request into the default branch of `repo` with what the settings name for it: the jobs that test it, and the
    /// checks that it must pass, where they name some.
    fn as_set(&self, repo: &Repo, mut ci: Ci) -> Ci {
        let mut required = Vec::new();
        for row in (self.mains)() {
            if row.repo == *repo {
                ci.tests.extend(row.workflows.into_values());
                required.extend(row.required);
            }
        }
        if !required.is_empty() {
            ci.required = required;
        }
        ci
    }

    /// How the PR stands now, in one read.
    pub(crate) fn pulled(&self, pr: &PullRequestRef) -> Result<Pulled> {
        self.api
            .holder()
            .rest(&format!("repos/{}/pulls/{}", pr.repo, pr.number))
    }

    /// The squash that GitHub would make of `pull`.
    pub(crate) fn squash(&self, pull: &Pulled) -> Result<Squashed> {
        let found: SquashAt = self
            .api
            .holder()
            .graphql(SQUASH, &[("id", &pull.node_id)])?;
        Ok(found.node)
    }

    /// What GitHub answers to `method` at `route` with `body`, a write on the account of `sign`.
    pub(crate) fn write(
        &self,
        method: &str,
        route: &str,
        body: &impl Serialize,
        sign: Sign<'_>,
    ) -> Result<String> {
        let body = serde_json::to_vec(body).map_err(|error| GitHubError::Shape {
            what: format!("the body for {route}"),
            answer: error.to_string(),
        })?;
        let env = self.api.tool.env.clone();
        let env = match sign.app {
            Some(app) => env.with_token(&app.token),
            None => env.without_tokens(),
        };
        let args = ["api", "-X", method, route, "--input", "-"];
        let command = self
            .api
            .tool
            .command(&args)
            .env(env)
            .input(body)
            .hold(sign.lock);
        let answer = command.answer(&self.api.tool.process);
        self.api.counts.note(
            Payer::of(sign.app.map(|app| app.account.as_str())),
            &args,
            &answer,
        );
        answer
    }

    /// The head GitHub holds for the PR now.
    fn pr_head(&self, pr: &PullRequestRef) -> Result<Sha> {
        let route = format!("repos/{}/pulls/{}", pr.repo, pr.number);
        Ok(self.api.of(&pr.repo).rest::<Pull>(&route)?.head.sha)
    }

    /// The text of `files` for an open PR: one compare of its base branch with the head, or, where the compare
    /// reaches GitHub's cap, the PR's own list, read while GitHub holds the same head on both sides of it.
    fn open_files(
        &self,
        github: &Uncopied<'_>,
        pr: &PullRequest,
    ) -> Result<Vec<FileDiff>> {
        match github.compare(&format!("refs/heads/{}", pr.base), pr.head_sha.as_str()) {
            Ok(compare) => Ok(compare.files),
            Err(GitHubError::Capped { .. }) => {
                let files = github.files(pr.reference.number)?;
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

impl GitHub for Gh {
    fn pull_request(
        &self,
        pr: Option<&str>,
        repo: Option<&Repo>,
        cwd: &Path,
    ) -> Result<PullRequest> {
        let mut args = vec!["pr", "view"];
        args.extend(pr);
        if let Some(repo) = repo {
            args.extend(["--repo", repo.as_str()]);
        }
        let fields = "url,headRefOid,baseRefName,baseRefOid,author,changedFiles,additions,deletions,state,headRefName,isDraft";
        args.extend(["--json", fields]);
        let out = self.api.unpaused(None, &args, || {
            self.api
                .tool
                .command(&args)
                .cwd(cwd)
                .answer(&self.api.tool.process)
        })?;
        let viewed: ViewedPr = Api::read("gh pr view", &out)?;
        viewed.read()
    }

    fn search(
        &self,
        kind: SearchKind,
        owners: &[&str],
        flags: &[&str],
    ) -> Result<Vec<SearchHit>> {
        let kind_name = kind.to_string();
        let fields = match kind {
            SearchKind::Prs => {
                "url,title,author,authorAssociation,createdAt,updatedAt,labels,assignees,isDraft"
            }
            SearchKind::Issues => {
                "url,title,author,authorAssociation,createdAt,updatedAt,labels,assignees"
            }
        };
        let owners: Vec<String> = owners.iter().map(|o| format!("--owner={o}")).collect();
        let mut args = vec![
            "search", &kind_name, "--state", "open", "--limit", "100", "--json", fields,
        ];
        args.extend(flags);
        args.extend(owners.iter().map(String::as_str));
        self.api.holder().json(&args)
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>> {
        self.api.each::<ActivityRaw, _>(prs)
    }

    fn touched(&self, pr: &PullRequestRef) -> Result<Touched> {
        let read = self
            .api
            .pull_requests::<TouchedRaw>(slice::from_ref(pr))?
            .whole()?
            .remove(pr);
        let unshown = || GitHubError::Shape {
            what: format!("who touched {pr}"),
            answer: "no such pull request".to_owned(),
        };
        let mut read = read.ok_or_else(unshown)?;
        while let Some(after) = read.next() {
            let page: CommitsAt = self
                .api
                .holder()
                .graphql(COMMITS, &[("id", &read.id), ("after", after)])?;
            read.add(page, pr)?;
        }
        read.whole(pr)
    }

    fn head_record(&self, pr: &PullRequestRef) -> Result<HeadRecord> {
        self.api.of(&pr.repo).head_record(pr)
    }

    fn checks(&self, prs: &[PullRequestRef]) -> Result<Answers<Ci>> {
        let kept = self.checked.as_ref().and_then(|kept| kept.checks(prs));
        kept.unwrap_or_else(|| self.checks_now(prs))
    }

    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<Answers<MergeState>> {
        self.api.each::<MergeStateRaw, _>(prs)
    }

    fn heads(&self, prs: &[PullRequestRef]) -> Result<Answers<Head>> {
        self.api.each::<HeadRaw, _>(prs)
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>> {
        self.api.each::<StateRaw, _>(prs)
    }

    fn tips(&self, prs: &[PullRequestRef]) -> Result<Answers<Tips>> {
        Ok(self
            .api
            .each::<TipsRaw, Option<Tips>>(prs)?
            .map(|_, tips| tips))
    }

    fn changed_paths(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<Option<Vec<String>>>> {
        self.paths(prs)
    }

    fn looks(&self, prs: &[PullRequestRef]) -> Result<Answers<Look>> {
        Ok(self
            .api
            .pull_requests::<LookRaw>(prs)?
            .map(|_, raw| Look::of(raw)))
    }

    fn settlements(&self, prs: &[PullRequestRef]) -> Result<Answers<Settlement>> {
        self.api.each::<SettledRaw, _>(prs)
    }

    /// Every path the PR changes at `pr.head_sha`, with the old path of each rename: from a copy, between the two commits
    /// that `pr` names. Else an open PR's come from one
    /// compare of its base branch with that commit, since a push may move the PR's own list; GitHub resolves a short
    /// name to a tag first, so the base is named as its branch. Where that compare reaches GitHub's cap of 300 files,
    /// the PR's own list is read instead, and holds only while GitHub's head is `pr.head_sha` after it. A merged PR's
    /// own list is final and is read instead: after a merge commit the base holds the head, and that compare lists
    /// nothing; the paths it names must be as many as the count read with the head.
    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>> {
        let url = pr.reference.to_string();
        let open = pr.state != PrState::Merged;
        let base = pr.base_sha.as_ref().filter(|_| open);
        let heads = base.map(|base| (base.clone(), pr.head_sha.clone()));
        if let Some(heads) = &heads {
            let kept = self.files.lock().whole();
            if let Some((at, paths)) = kept.get(&url)
                && at == heads
            {
                return Ok(paths.clone());
            }
        }
        let files = self.held(
            &pr.reference.repo,
            |copy| match &pr.base_sha {
                Some(base) => Ends {
                    base: base.clone(),
                    head: pr.head_sha.clone(),
                    files: pr.changed_count,
                }
                .listed(copy, &pr.reference),
                None => self.ends(&pr.reference)?.listed(copy, &pr.reference),
            },
            |github| match open {
                true => self.open_files(github, pr),
                false => github.files(pr.reference.number),
            },
        )?;
        // A path whose type changes, as from a link to a file, stands there twice: removed and added.
        let named: HashSet<&str> =
            files.iter().map(|file| file.filename.as_str()).collect();
        if !open && named.len() as u64 != pr.changed_count {
            return Err(GitHubError::Miscounted {
                url,
                head: pr.head_sha.clone(),
                counted: pr.changed_count,
                source_list: "its merged file list".into(),
                listed: named.len(),
            });
        }
        let mut seen = HashSet::new();
        let paths: Vec<String> = files
            .iter()
            .flat_map(FileDiff::paths)
            .filter(|path| seen.insert(*path))
            .map(str::to_owned)
            .collect();
        if let Some(heads) = heads {
            self.files
                .lock()
                .whole()
                .insert(url, (heads, paths.clone()));
        }
        Ok(paths)
    }

    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<FileDiff>> {
        self.held(
            &pr.repo,
            |copy| self.ends(pr)?.files(copy, pr),
            |github| github.files(pr.number),
        )
    }

    fn parents(&self, repo: &Repo, sha: &Sha) -> Result<Vec<Sha>> {
        self.held_at(
            repo,
            |copy| copy.parents(repo, sha),
            |github| github.parents(sha),
        )
    }

    fn compare(&self, repo: &Repo, base: &str, head: &str) -> Result<Compare> {
        self.held_between(
            repo,
            (base, head),
            |copy, ends| copy.compare(repo, ends).map(Arc::unwrap_or_clone),
            |github| github.compare(base, head),
        )
    }

    fn known(&self, repo: &Repo, commits: &BTreeSet<Sha>) -> Result<BTreeSet<Sha>> {
        self.api.of(repo).known(repo, commits)
    }

    fn carriers(
        &self,
        repo: &Repo,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeMap<Sha, Vec<Carrier>>> {
        self.api.of(repo).carriers(repo, commits)
    }

    fn contains(&self, repo: &Repo, ancestor: &Sha, head: &str) -> Result<bool> {
        self.held_between(
            repo,
            (ancestor.as_str(), head),
            |copy, (older, newer)| copy.holds(repo, newer, older),
            |github| {
                let standing: Standing = github.compared(ancestor.as_str(), head)?;
                Ok(standing.status != Side::Lacking)
            },
        )
    }

    fn ahead(&self, repo: &Repo, base: &Sha, head: &str) -> Result<u64> {
        self.held_between(
            repo,
            (base.as_str(), head),
            |copy, ends| copy.ahead(repo, ends),
            |github| Ok(github.compared::<Ahead>(base.as_str(), head)?.ahead_by),
        )
    }

    fn merge_base(&self, repo: &Repo, base: &str, head: &str) -> Result<Sha> {
        self.held_between(
            repo,
            (base, head),
            |copy, ends| copy.fork(repo, ends),
            |github| {
                let shared: MergeBase = github.compared(base, head)?;
                Ok(shared.merge_base_commit.sha)
            },
        )
    }

    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<Sha>> {
        self.held(
            &pr.repo,
            |copy| {
                let ends = self.ends(pr)?;
                copy.commits(&pr.repo, (&ends.base, &ends.head))
            },
            |github| github.commits(pr.number),
        )
    }

    fn merged_below(&self, pr: &PullRequestRef) -> Result<Vec<Merged>> {
        let mut read = self
            .api
            .pull_requests::<MergedBelowRaw>(slice::from_ref(pr))?
            .whole()?;
        Ok(read
            .remove(pr)
            .map(|raw| raw.others(pr))
            .unwrap_or_default())
    }

    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>> {
        let reviews: Vec<Review> = self.api.holder().list(&format!(
            "repos/{}/pulls/{}/reviews?per_page=100",
            pr.repo, pr.number
        ))?;
        Ok(reviews.into_iter().map(GitHubReview::from).collect())
    }

    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>> {
        let comments: Vec<Comment> = self.api.holder().list(&format!(
            "repos/{}/issues/{}/comments?per_page=100",
            pr.repo, pr.number
        ))?;
        Ok(comments.into_iter().map(Note::from).collect())
    }

    fn inline(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>> {
        let inline: Vec<Inline> = self.api.holder().list(&format!(
            "repos/{}/pulls/{}/comments?per_page=100",
            pr.repo, pr.number
        ))?;
        Ok(inline.into_iter().map(Spoken::from).collect())
    }

    fn by_insider(&self, pr: &PullRequestRef, posted: PostId) -> Result<bool> {
        Ok(self
            .api
            .holder()
            .rest::<WrittenBy>(&posted.route(pr))?
            .inside())
    }

    fn pr_text(&self, pr: &PullRequestRef) -> Result<PrText> {
        let (issue, pull) = (
            format!("repos/{}/issues/{}", pr.repo, pr.number),
            format!("repos/{}/pulls/{}", pr.repo, pr.number),
        );
        let head: Pull = self.api.holder().rest(&pull)?;
        let change = self.api.holder().run(&[
            "api",
            "-H",
            "Accept: application/vnd.github.diff",
            &pull,
        ])?;
        let mut texts = PrText::default();
        let ours = head.written.ours();
        for text in [head.title, head.written.body.unwrap_or_default(), change] {
            texts.add(ours, &text);
        }
        for route in [
            format!("{issue}/comments?per_page=100"),
            format!("{pull}/reviews?per_page=100"),
            format!("{pull}/comments?per_page=100"),
        ] {
            for written in self.api.holder().list::<Written>(&route)? {
                texts.add(written.ours(), written.body.as_deref().unwrap_or_default());
            }
        }
        Ok(texts)
    }

    fn repo_default_branch(&self, repo: &Repo) -> Result<String> {
        Ok(self
            .api
            .of(repo)
            .rest::<Repository>(&format!("repos/{repo}"))?
            .default_branch)
    }

    fn guarded(&self, repo: &Repo, branch: &str) -> Result<bool> {
        let api = self.api.of(repo);
        let named = UrlWord(branch);
        let rules =
            api.rest::<Vec<BranchRule>>(&format!("repos/{repo}/rules/branches/{named}"));
        // GitHub answers 403 where the plan of a private repository has no rulesets, and to a login that may not read them.
        let untold = match rules {
            Ok(rules) if !rules.is_empty() => return Ok(true),
            Ok(_) => None,
            Err(error) if error.refused(|status| status == 403) => Some(error),
            Err(error) => return Err(error),
        };
        match api.rest::<Branch>(&format!("repos/{repo}/branches/{named}")) {
            // Its rulesets count here too.
            Ok(branch) => Ok(branch.protected),
            Err(error) if error.refused(|status| status == 404) => {
                let Some(untold) = untold else {
                    return Ok(false);
                };
                // A public repository has its rulesets on every plan, so this login may not read them.
                let seen: Visibility = api.rest(&format!("repos/{repo}"))?;
                if seen.private { Ok(false) } else { Err(untold) }
            }
            Err(error) => Err(error),
        }
    }

    fn open_pr(&self, repo: &Repo, branch: &str) -> Result<Option<PullRequestRef>> {
        let head = format!("{}:{branch}", repo.owner());
        let route = format!(
            "repos/{repo}/pulls?state=open&per_page=1&head={}",
            UrlWord(&head)
        );
        let listed = self.api.of(repo).rest::<Vec<Listed>>(&route)?;
        Ok(listed.into_iter().next().map(|pr| pr.html_url))
    }

    fn head_runs(&self, repo: &Repo, sha: &Sha) -> Result<Vec<ActionsRun>> {
        let pages: Vec<Runs> = self.api.of(repo).pages(&format!(
            "repos/{repo}/actions/runs?head_sha={sha}&per_page=100"
        ))?;
        let runs = pages.into_iter().flat_map(|page| page.workflow_runs);
        Ok(runs.map(ActionsRun::from).collect())
    }

    fn run_stand(&self, run: &RunRef) -> Result<RunStand> {
        let route = format!("repos/{}/actions/runs/{}", run.repo, run.id);
        let ended = self.api.of(&run.repo).rest::<rest::Run>(&route)?.ended();
        let waits = ended.is_none()
            && !self
                .api
                .of(&run.repo)
                .rest::<Vec<IgnoredAny>>(&format!("{route}/pending_deployments"))?
                .is_empty();
        // Read last, so an approval given since the run was read is in it.
        let answers = self
            .api
            .of(&run.repo)
            .rest::<Vec<Approval>>(&format!("{route}/approvals"))?;
        Ok(RunStand::of(ended, waits, answers))
    }

    fn run_jobs(&self, repo: &Repo, run: u64) -> Result<Vec<u64>> {
        let jobs = self
            .api
            .of(repo)
            .jobs(&format!("repos/{repo}/actions/runs/{run}/jobs"))?;
        Ok(jobs.into_iter().map(|job| job.id).collect())
    }

    fn job_attempts(&self, repo: &Repo, run: u64) -> Result<Vec<JobAttempt>> {
        let jobs = self.api.of(repo).jobs(&format!(
            "repos/{repo}/actions/runs/{run}/jobs?filter=all&per_page=100"
        ))?;
        let mut attempts: Vec<JobAttempt> =
            jobs.into_iter().map(JobAttempt::from).collect();
        let cut = |job: &&mut JobAttempt| {
            job.machine && job.conclusion == Some(Conclusion::Cancelled)
        };
        for job in attempts.iter_mut().filter(cut) {
            // GitHub ends one that hangs and one that a person stops alike; its note tells them apart.
            if self
                .annotations(repo, job.id)?
                .iter()
                .any(Annotation::over_time)
            {
                job.conclusion = Some(Conclusion::TimedOut);
            }
        }
        Ok(attempts)
    }

    fn job_log(&self, repo: &Repo, job: u64) -> Result<String> {
        self.api
            .of(repo)
            .run(&["api", &format!("repos/{repo}/actions/jobs/{job}/logs")])
    }

    fn runs(
        &self,
        repo: &Repo,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>> {
        let mut route = format!(
            "repos/{repo}/actions/workflows/{}/runs?event={}",
            UrlWord(workflow),
            UrlWord(event)
        );
        if let Some(branch) = branch.filter(|b| !b.is_empty()) {
            route.push_str(&format!("&branch={}", UrlWord(branch)));
        }
        route.push_str(&format!("&per_page={RUNS}"));
        let page: Runs = self.api.of(repo).rest(&route)?;
        Ok(page
            .workflow_runs
            .into_iter()
            .map(|run| run.of(workflow))
            .collect())
    }

    fn queued_runs(
        &self,
        repo: &Repo,
        workflow: &str,
        branch: &str,
    ) -> Result<Vec<WorkflowRun>> {
        // GitHub names the branch of a group `gh-readonly-queue/main/pr-7-<the commit below it>`, and filters by whole
        // names alone: a page holds the groups of all branches.
        let route = format!(
            "repos/{repo}/actions/workflows/{}/runs?event=merge_group&per_page=100",
            UrlWord(workflow)
        );
        let groups = format!("gh-readonly-queue/{branch}/pr-");
        let page: Runs = self.api.of(repo).rest(&route)?;
        Ok(page
            .workflow_runs
            .into_iter()
            .filter(|run| {
                let from = run.head_branch.as_deref();
                from.is_some_and(|from| from.starts_with(&groups))
            })
            .map(|run| run.of(workflow))
            .collect())
    }

    fn workflow_run(&self, run: &RunRef, workflow: &str) -> Result<WorkflowRun> {
        let route = format!("repos/{}/actions/runs/{}", run.repo, run.id);
        Ok(self
            .api
            .of(&run.repo)
            .rest::<rest::Run>(&route)?
            .of(workflow))
    }

    fn opened_by(&self, repo: &Repo, author: &str) -> Result<Vec<Opened>> {
        let words = [
            "pr",
            "list",
            "-R",
            repo.as_str(),
            "--state",
            "all",
            "--author",
            author,
        ];
        let most = Opened::MOST.to_string();
        let asked = ["--limit", &most, "--json", Opened::FIELDS];
        self.api.of(repo).json(&[&words[..], &asked].concat())
    }

    fn repositories(&self, owner: &str) -> Result<Vec<Repo>> {
        let found: OwnerRaw = self
            .api
            .holder()
            .graphql(REPOSITORIES, &[("owner", owner)])?;
        found.repos().ok_or_else(|| GitHubError::Shape {
            what: format!("the repositories of {owner}"),
            answer: "no such account".to_owned(),
        })
    }

    fn open_pulls(&self, repo: &Repo) -> Result<Vec<OpenPull>> {
        let found: OpenRaw = self.api.repository(repo, OPEN, &[])?;
        Ok(found.of(repo))
    }

    fn open_heads(&self, repos: &[Repo]) -> BTreeMap<Repo, Result<Vec<OpenHead>>> {
        self.api.open_heads(repos)
    }

    // The App's token may not read a commit's statuses, which stand among its checks.
    fn branch_checks(&self, repo: &Repo, branch: &str) -> Result<BranchChecks> {
        let named = format!("refs/heads/{branch}");
        let texts = [
            ("owner", repo.owner()),
            ("name", repo.name()),
            ("branch", &named),
        ];
        let found: InRepository<BranchChecksRaw> =
            self.api.holder().graphql(BRANCH_CHECKS, &texts)?;
        let found = found.repository.ok_or_else(|| GitHubError::Unreadable {
            repo: repo.to_owned(),
        })?;
        found.last().ok_or_else(|| GitHubError::NoRef {
            repo: repo.to_owned(),
            refs: branch.to_owned(),
        })
    }

    fn newest(&self, repo: &Repo) -> Result<Vec<Headline>> {
        let found: NewestRaw = self.api.repository(repo, NEWEST, &[])?;
        Ok(found.of(repo))
    }

    fn merged(
        &self,
        repo: &Repo,
        head: &str,
        after: Option<&Sha>,
    ) -> Result<Vec<Landed>> {
        let found: HistoryAt = self.api.repository(repo, MERGED, &[("head", head)])?;
        let commits = found.object.ok_or_else(|| GitHubError::NoRef {
            repo: repo.to_owned(),
            refs: head.to_owned(),
        })?;
        let merged = commits
            .history
            .nodes
            .into_iter()
            .take_while(|commit| Some(&commit.oid) != after);
        Ok(merged
            .map(|commit| Landed {
                pr: commit.associated_pull_requests.nodes.first().map(|pr| {
                    PullRequestRef {
                        repo: repo.to_owned(),
                        number: pr.number,
                    }
                }),
                commit: commit.oid,
                tree: commit.tree.oid,
                parent: commit.parents.nodes.into_iter().next().map(|one| one.oid),
            })
            .collect())
    }

    /// A job's id is its check run's.
    fn annotations(&self, repo: &Repo, check_run: u64) -> Result<Vec<Annotation>> {
        self.api.holder().rest(&format!(
            "repos/{repo}/check-runs/{check_run}/annotations?per_page=100"
        ))
    }

    /// GitHub answers null both for a commit without the file and for a ref it cannot resolve, so the commit is asked
    /// too.
    fn file_texts(
        &self,
        repo: &Repo,
        paths: &[&str],
        git_ref: &str,
    ) -> Result<HashMap<String, Option<String>>> {
        self.held_between(
            repo,
            (git_ref, git_ref),
            |copy, (at, _)| in_parts(paths, |some| copy.texts(repo, at, some)),
            |github| {
                let batches: Vec<&[&str]> = paths.chunks(FilesAt::BATCH).collect();
                let mut texts = HashMap::new();
                for together in batches.chunks(AT_ONCE) {
                    thread::scope(|scope| {
                        let asked = together
                            .iter()
                            .map(|batch| scope.beside(|| github.texts(batch, git_ref)));
                        let asked: Vec<_> = asked.collect();
                        for answer in asked.into_iter().map(ScopedAnswer::joined) {
                            texts.extend(answer?);
                        }
                        Ok::<_, GitHubError>(())
                    })?;
                }
                Ok(texts)
            },
        )
    }

    fn published(&self, release: &ReleaseRef) -> Result<bool> {
        let found: ReleaseAt =
            self.api
                .repository(&release.repo, RELEASE, &[("tag", &release.tag)])?;
        Ok(found.release.is_some_and(|release| !release.is_draft))
    }

    /// The signer is named whole: `--signer-workflow` also takes a file whose name begins as `workflow` does.
    fn built(&self, file: &Path, commit: &Commit, workflow: &str) -> Result<()> {
        let branch = format!("refs/heads/{}", Commit::MAIN);
        let signer = format!("{}/{workflow}@{branch}", commit.url());
        let file = file.to_string_lossy();
        self.api.of(&commit.repo).run(&[
            "attestation",
            "verify",
            &file,
            "--repo",
            commit.repo.as_str(),
            "--cert-identity",
            &signer,
            "--source-ref",
            &branch,
            "--source-digest",
            commit.rev.as_str(),
            "--deny-self-hosted-runners",
        ])?;
        Ok(())
    }

    /// A pull request with the label is left out.
    fn issues(&self, repo: &Repo, label: &str, creator: &str) -> Result<Vec<Issue>> {
        let route = format!(
            "repos/{repo}/issues?state=open&labels={}&creator={}&per_page={ISSUES}",
            UrlWord(label),
            UrlWord(creator)
        );
        let mut issues: Vec<ListedIssue> = self.api.holder().rest(&route)?;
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
        self.api
            .holder()
            .rest(&format!("repos/{}/issues/{}", issue.repo, issue.number))
    }
}
