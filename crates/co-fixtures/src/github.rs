//! `FakeGitHub`, a `GitHub` answered from maps a test fills, or from a local repository for commits and compares; and
//! `ScriptedGh`, a `gh` program that records each call and prints the answers a test gave, for the live `Gh`.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        VecDeque,
    },
    fs,
    mem,
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Condvar,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
    },
    time::Duration,
};

use co_core::{
    At,
    Doer,
    PrState,
    PullRequestRef,
    ReleaseRef,
    Repo as RepoName,
    RunRef,
    Sha,
    Whole as _,
};
use co_github::{
    Act,
    ActError,
    Acting,
    ActionsRun,
    Activity,
    Annotation,
    Answers,
    Base,
    Before,
    BranchChecks,
    ByPr,
    COMPARE_FILES,
    Carrier,
    Ci,
    Commit,
    Compare,
    FileDiff,
    Gh,
    GitHub,
    GitHubError,
    GitHubReview,
    GitReads,
    Head,
    HeadRecord,
    Headline,
    HeldBack,
    Issue,
    IssueText,
    JobAttempt,
    Landed,
    Login,
    Look,
    MergeMethod,
    MergeMethods,
    MergeState,
    MergeStatus,
    Merged,
    Note,
    OpenHead,
    OpenPull,
    Opened,
    PR_FILES,
    PinState,
    PostId,
    PrText,
    PullRequest,
    Reason,
    RollupState,
    RunStand,
    SearchHit,
    SearchKind,
    Seen,
    Settlement,
    Size,
    Spoken,
    TakenBack,
    Tips,
    Touched,
    Unread,
    WorkflowRun,
    github::Result,
};
use tempfile::TempDir;

use crate::{
    Prepared,
    Program,
    prepared::Folder,
    store,
    tasks,
    tasks::{
        BASE_TIP,
        commit_id,
    },
};

/// The repository every fake answer names.
pub const REPO: &str = tasks::REPO;
/// The branch the fake's PRs are based on, as GitHub names a repository's default branch.
pub const TRUNK: &str = "trunk";
/// GitHub's answer for a request of which one check of an app passed, and no workflow was made.
pub const SIGNED_OFF: &str = include_str!("../tests/fixtures/github/signed-off.json");
/// The merge methods of a repository that allows each.
pub const ALL_METHODS: MergeMethods = MergeMethods {
    rebase: true,
    merge: true,
    squash: true,
};

/// The sample's owner, `[owner] login` of its settings.
pub const OWNER_LOGIN: &str = "ada";
/// The sample's App, `[app] login` of its settings, as `gh` gives it.
pub const APP_LOGIN: &str = "app/ada-s-agent";
/// The same as the REST API gives it.
pub const BOT_LOGIN: &str = "ada-s-agent[bot]";

/// The login of the company's App.
pub fn app() -> Login {
    Login::from(APP_LOGIN)
}

/// An open PR the App opened against `main`, at `head`, with nothing else read.
pub fn opened(reference: PullRequestRef, head: impl AsRef<str>) -> PullRequest {
    PullRequest {
        reference,
        head_sha: commit_id(head.as_ref()),
        base: "main".into(),
        author: app(),
        bot: true,
        changed_count: 0,
        lines: None,
        state: PrState::Open,
        head_branch: String::new(),
        base_sha: None,
        draft: false,
    }
}

/// The head at `sha` of an open request that `author` opened, one of the repository's own people, asking nobody's review.
pub fn head_by(author: &str, sha: impl AsRef<str>) -> Head {
    Head {
        sha: commit_id(sha.as_ref()),
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        size: Size {
            files: 1,
            added: 1,
            removed: 0,
        },
        state: PrState::Open,
        draft: false,
        fork: false,
        author: Login::from(author),
        member: true,
        base: "main".to_owned(),
        branch: "theirs".to_owned(),
        deleted_base: None,
        asked: Vec::new(),
    }
}

/// How GitHub merges an open request into its repository's default branch, `status` as its `mergeStateStatus`, with nothing
/// against it.
pub fn open_state(status: MergeStatus) -> MergeState {
    MergeState {
        status,
        decision: None,
        rebaseable: true,
        state: PrState::Open,
        stacked_on: None,
        base: "main".to_owned(),
        default_branch: "main".to_owned(),
        by_itself: false,
        landed: None,
        vetoers: Vec::new(),
        methods: ALL_METHODS,
    }
}

/// CI on `head` of the App's PR from `branch` into `base`, with `state` and no check named.
pub fn ci_at(
    head: impl AsRef<str>,
    state: Option<RollupState>,
    branch: &str,
    base: &str,
) -> Ci {
    Ci {
        head: commit_id(head.as_ref()),
        size: Size {
            files: 0,
            added: 0,
            removed: 0,
        },
        draft: false,
        state,
        failing: Vec::new(),
        refused: Vec::new(),
        unstarted: Vec::new(),
        failed: None,
        last_owed: None,
        cancelled: Vec::new(),
        running: Vec::new(),
        awaits_first: false,
        required: Vec::new(),
        tests: Vec::new(),
        opener: app(),
        branch: branch.into(),
        base: base.into(),
        into_default: base == TRUNK,
        title: String::new(),
        cross: false,
        passed: Vec::new(),
        checks: Vec::new(),
    }
}

/// What a test has happen while the fake answers a read.
pub type Meanwhile = Box<dyn FnOnce() + Send>;

/// A GitHub answered from maps a test fills: each read answers from its map, a missing entry as GitHub answers an
/// unknown one. With `clone`, a commit's parents and every compare are read from that local repository, as GitHub
/// computes them.
#[derive(Default)]
pub struct FakeGitHub {
    /// The commits that it holds, as [`GitHub::known`] tells them.
    pub known: BTreeSet<Sha>,
    /// The PRs that some of them belong to, as [`GitHub::carriers`] tells them.
    pub carriers: BTreeMap<Sha, Vec<Carrier>>,
    /// Whether it does not tell which commits it holds.
    pub untold: bool,
    /// Each PR by its link.
    pub prs: BTreeMap<String, PullRequest>,
    /// Whether the look at a merge's start, with the login that merges, shows no block where
    /// [`FakeGitHub::merge_state`] tells one.
    pub unblocked: bool,
    /// Whether GitHub does not answer which branch is the default one.
    pub unnamed: AtomicBool,
    /// The branches a ruleset or a protection guards.
    pub guarded: BTreeSet<String>,
    /// How the checks of each branch last ended, by its repository and its name.
    pub branch_checks: BTreeMap<[String; 2], BranchChecks>,
    /// Each PR's changed paths by its link.
    pub files: BTreeMap<String, Vec<String>>,
    /// The old path of each renamed path, as a PR's own file list gives it.
    pub renamed: BTreeMap<String, String>,
    /// The paths that a PR's own file list gives as removed.
    pub removed: BTreeSet<String>,
    /// The patch of each path that has one, as a PR's own file list gives it.
    pub patches: BTreeMap<String, String>,
    /// How many lines each path's patch adds and removes, by path; 1 where unnamed.
    pub changes: BTreeMap<String, u64>,
    /// Each local revision's commit.
    pub commits: BTreeMap<String, String>,
    /// The commits on origin's main.
    pub main: BTreeSet<String>,
    /// GitHub's record of each PR's head by its link.
    pub records: BTreeMap<String, HeadRecord>,
    /// Each PR's GitHub reviews by its link.
    pub posted: BTreeMap<String, Vec<GitHubReview>>,
    /// The merged PRs that commits of each other one belong to.
    pub landed: Vec<Merged>,
    /// Each PR's commits older than its head.
    pub older: BTreeMap<String, Vec<Sha>>,
    /// The comments on each PR's conversation by its link, oldest first; a test adds one with [`FakeGitHub::say`].
    pub conversations: Mutex<BTreeMap<String, Vec<Note>>>,
    /// The comments on lines of each PR's change by its link, oldest first.
    pub inline: BTreeMap<String, Vec<Spoken>>,
    /// How often a conversation was read whole.
    pub conversation_reads: AtomicUsize,
    /// Whether one of the repository's own people wrote each post that is asked for alone; a post not here is deleted.
    pub by_insiders: BTreeMap<PostId, bool>,
    /// How often one post was asked for its writer.
    pub writer_reads: AtomicUsize,
    /// Each comment asked for: the PR's link and the text.
    pub comments: Mutex<Vec<(String, String)>>,
    /// Whether it takes each act without an answer, as over a line that breaks.
    pub is_silent: AtomicBool,
    /// Each merge asked for: the PR's link, the head and the method.
    pub merged: Mutex<Vec<(String, String, MergeMethod)>>,
    /// The merged PR that each PR takes back and nothing else, both by their links.
    pub reverts: BTreeMap<String, (String, At)>,
    /// Each PR's state by its link.
    pub states: BTreeMap<String, PrState>,
    /// The PRs GitHub marks drafts, by link.
    pub drafts: BTreeSet<String>,
    /// `gh search` results by kind and filter flags joined by a space.
    pub found: BTreeMap<(SearchKind, String), Vec<SearchHit>>,
    /// The filter flags, joined by a space, whose searches fail.
    pub unsearched: BTreeSet<String>,
    /// Each PR's pushes, comments and reviews by its link.
    pub activities: BTreeMap<String, Activity>,
    /// Everybody who touched each PR by its link.
    pub touched: BTreeMap<String, Touched>,
    /// How CI stands on each PR by its link.
    pub ci: BTreeMap<String, Ci>,
    /// How it stood at the first read, for PRs whose CI ran again before the second.
    pub ci_first: Option<BTreeMap<String, Ci>>,
    /// How often `checks` was asked.
    pub checks_asked: AtomicUsize,
    /// How often `look` was asked.
    pub looks_asked: AtomicUsize,
    /// The heads the first looks show, one each, for a PR pushed to between a look and its checks. Any other look shows
    /// the head its checks have.
    pub looked_heads: Vec<Sha>,
    /// Each PR's head by its link.
    pub head_states: BTreeMap<String, Head>,
    /// How each PR was settled by its link.
    pub settled: BTreeMap<String, Settlement>,
    /// Each PR's merge state by its link.
    pub merge_state: BTreeMap<String, MergeState>,
    /// What the first reads of the PRs' merge states answer, one each, in place of `merge_state`.
    pub merge_states_first: Mutex<VecDeque<BTreeMap<String, MergeState>>>,
    /// What GitHub shows of the PRs since somebody approved one while the test ran.
    pub since: Mutex<Option<Since>>,
    /// The runs of a repository's workflow by the event that started them and their branch, newest first.
    pub workflow_runs: Mutex<BTreeMap<[String; 4], Vec<WorkflowRun>>>,
    /// The runs read alone, by their link.
    pub followed_runs: Mutex<BTreeMap<String, WorkflowRun>>,
    /// The commit and the workflow file that each program was built of, by its content.
    pub built_of: BTreeMap<Vec<u8>, (Commit, String)>,
    /// Whether nobody is signed in who could ask for such a record.
    pub signed_out: bool,
    /// The workflow runs Actions lists at each repository and commit, newest first.
    pub head_runs_at: BTreeMap<(String, String), Vec<ActionsRun>>,
    /// How each run stands, by its link; one not here is not found.
    pub run_stands: BTreeMap<String, RunStand>,
    /// How the first run read stands, whichever it is, in place of `run_stands`.
    pub run_first: Mutex<Option<RunStand>>,
    /// Every attempt at a run's jobs, by repository and run id.
    pub attempts: BTreeMap<(String, u64), Vec<JobAttempt>>,
    /// The ids of each run's jobs by repository and run id.
    pub jobs: BTreeMap<(String, u64), Vec<u64>>,
    /// Each job's log by repository and job id.
    pub logs: BTreeMap<(String, u64), String>,
    /// A branch's commits, newest first, by repository.
    pub merged_in: BTreeMap<String, Vec<Landed>>,
    /// The pull requests that an account opened, by repository and account; one not here is not found.
    pub opened: BTreeMap<(String, String), Vec<Opened>>,
    /// The open and merged pull requests of each repository, the newest first.
    pub newest_in: BTreeMap<String, Vec<Headline>>,
    /// The repositories of each account; one not here does not answer.
    pub repositories_of: BTreeMap<String, Vec<RepoName>>,
    /// The open pull requests of each repository.
    pub open_in: BTreeMap<String, Vec<OpenPull>>,
    /// The same as a test shows them while the program runs, in place of the first ones.
    pub open_now: Mutex<BTreeMap<String, Vec<OpenPull>>>,
    /// How often it told them.
    pub open_told: AtomicUsize,
    /// GitHub's compares by base and head.
    pub compares: BTreeMap<(String, String), Compare>,
    /// The compare every pair answers with where `compares` names none.
    pub compare_any: Option<Compare>,
    /// How many commits a head has that its base lacks, by repository, base and head.
    pub aheads: BTreeMap<(String, String, String), u64>,
    /// Each repository, ancestor and head whose history holds the ancestor.
    pub holds: BTreeSet<(String, String, String)>,
    /// The same for a history that does not hold it.
    pub lacks: BTreeSet<(String, String, String)>,
    /// The workflow files that are not there.
    pub gone_workflows: Mutex<BTreeSet<String>>,
    /// The accounts whose limit is used up: the batched reads tell nothing of their PRs, and no list is given.
    pub paused: BTreeSet<String>,
    /// The batched reads that fail, as GitHub's answer to a query it refused.
    pub failing: BTreeSet<Batch>,
    /// The batched reads whose next one fails, each answering again from the one after.
    pub failing_once: Mutex<BTreeSet<Batch>>,
    /// What the first read of the PRs' states answers, in place of `settled`.
    pub settled_first: Mutex<Option<BTreeMap<String, Settlement>>>,
    /// What happens once, while a read of the PRs' states is in flight.
    pub while_settling: Mutex<Option<Meanwhile>>,
    /// What happens once, while a PR's files are listed.
    pub while_listing: Mutex<Option<Meanwhile>>,
    /// What happens once, while the checks of PRs are read.
    pub while_checking: Mutex<Option<Meanwhile>>,
    /// What happens once, while PRs are looked at.
    pub while_looking: Mutex<Option<Meanwhile>>,
    /// Each commit's parents, answered before `clone`'s for every sha it names.
    pub parents_of: BTreeMap<String, Vec<String>>,
    /// Whether every parents read fails.
    pub parents_fail: bool,
    /// The local repository commits and compares are read from.
    pub clone: Option<PathBuf>,
    /// Reads of `clone` that answer before the next one fails; None never fails.
    pub fail_after: Option<usize>,
    /// Each parents, compare, contains and merge base read, in order.
    pub asked: Mutex<Vec<Asked>>,
    /// How many PR reads were answered or refused.
    pub pull_reads: AtomicUsize,
    /// How many lists of a PR's files were asked for.
    pub file_reads: AtomicUsize,
    /// The PRs each batched read last asked about, lowercase.
    pub batched: Mutex<BTreeMap<Batch, Vec<String>>>,
    /// Reads that answer only once asked together.
    pub together: Vec<Together>,
    /// Each file's text by repository, path and ref.
    pub texts: BTreeMap<(String, String, String), String>,
    /// The releases that are out.
    pub published: BTreeSet<ReleaseRef>,
    /// The repositories it shows nobody.
    pub hidden: BTreeSet<RepoName>,
    /// Each watched list of open issues, by repository, label and who opened them.
    pub issues_of: BTreeMap<(String, String, String), Vec<Issue>>,
    /// The first answer of `issues`, whatever it is asked, in place of `issues_of`'s.
    pub issues_first: Mutex<Option<Vec<Issue>>>,
    /// What stands in each issue, by its number's PR link; an unnamed one does not answer.
    pub issue_texts: BTreeMap<String, IssueText>,
    /// The calls of [`GitHub`] since [`FakeGitHub::take_calls`], by the read's name.
    pub called: Mutex<BTreeMap<&'static str, Called>>,
}

/// The calls of one read of [`GitHub`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Called {
    /// How many there were.
    pub calls: usize,
    /// How many pull requests they asked about in all; a call about anything else counts one.
    pub items: usize,
    /// Why they were made, where the caller says so.
    pub whys: BTreeSet<String>,
}

/// How long a read a [`Together`] holds waits for the others before it fails.
const TOGETHER: Duration = Duration::from_secs(30);

/// Reads that answer only once `count` of them are in flight at the same time: a double for a caller that asks them
/// at once. One asked while fewer are in flight waits up to [`TOGETHER`] for the rest, then fails.
#[derive(Debug, Default)]
pub struct Together {
    /// The reads it holds.
    pub reads: Vec<Read>,
    /// How many of them must be in flight at once.
    pub count: usize,
    arrived: Mutex<usize>,
    all_in: Condvar,
}

/// A read a [`Together`] can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// `search`.
    Search,
    /// A compare of two commits.
    Compare,
    /// Whether a branch or a head holds a commit.
    Contains,
    /// A list of a PR's files.
    Files,
    /// A batched read.
    Batch(Batch),
}

impl Together {
    /// `count` of `reads` that answer only together.
    pub fn new(reads: Vec<Read>, count: usize) -> Together {
        Together {
            reads,
            count,
            ..Together::default()
        }
    }

    /// Waits until `count` reads arrived; false when [`TOGETHER`] passed first.
    fn arrive(&self) -> bool {
        let mut arrived = self.arrived.lock().whole();
        *arrived += 1;
        self.all_in.notify_all();
        let (arrived, waited) = self
            .all_in
            .wait_timeout_while(arrived, TOGETHER, |arrived| *arrived < self.count)
            .whole();
        drop(arrived);
        !waited.timed_out()
    }
}

/// A read that asks about many PRs in one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Batch {
    /// `activity`.
    Activity,
    /// `checks`.
    Checks,
    /// `merge_states`.
    MergeStates,
    /// `heads`.
    Heads,
    /// `pr_states`.
    PrStates,
    /// `tips`.
    Tips,
    /// `changed_paths`.
    ChangedPaths,
    /// `settlements`.
    Settlements,
    /// `by_insider`, which asks for one post.
    Writer,
}

/// One read of commits or compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// A commit's parents.
    Parents(String),
    /// A compare of a base with a head, in a repository.
    Compare(String, String, String),
    /// Whether a head's history holds an ancestor, in a repository.
    Contains(String, String, String),
    /// The merge base of a base and a head, in a repository.
    MergeBase(String, String, String),
    /// How many commits a head has that its base lacks, of a repository, a base and a head.
    Ahead(String, String, String),
    /// The texts of files asked together, by their repository, paths and ref.
    FileTexts(String, Vec<String>, String),
    /// Whether a release is out.
    Published(ReleaseRef),
}

/// A local repository as the fake and the suites drive it.
pub trait Repo {
    /// `git <args>` here, past the company's shims, as author and committer `t`; its output, a failure as GitHub's.
    fn git(&self, args: &[&str]) -> Result<String>;

    /// The clone here holds origin's default branch, called `branch`, at `commit`, as after `git clone`.
    fn holds_origins(&self, branch: &str, commit: &str) {
        let named = format!("refs/remotes/origin/{branch}");
        self.run(&["update-ref", &named, commit]);
        self.run(&["symbolic-ref", "refs/remotes/origin/HEAD", &named]);
    }

    /// `git <args>` here for a suite's setup: its output trimmed; a failure fails the suite.
    fn run(&self, args: &[&str]) -> String {
        self.git(args)
            .unwrap_or_else(|e| panic!("{e}"))
            .trim()
            .to_owned()
    }

    /// Commits what `paths` hold here, files gone from them too, as `subject`.
    fn commit_paths(&self, paths: &[&str], subject: &str) {
        self.run(&[&["add"], paths].concat());
        self.run(&["commit", "-q", "-m", subject]);
    }

    /// The commit its head is at.
    fn head(&self) -> String {
        self.run(&["rev-parse", "HEAD"])
    }

    /// Commits every file here with `message`; the new commit.
    fn commit_all(&self, message: &str) -> String {
        self.commit_paths(&["."], message);
        self.head()
    }

    /// Makes this folder, files it holds included, a repository on `branch` with no commit, as `git init` does; its
    /// `.git` is a copy of one prepared repository's.
    fn init(&self, branch: &str);

    /// Makes `to`, which must not exist, a copy of this repository's folder.
    fn copy_to(&self, to: &Path);

    /// Points a copied clone, whose origin's address is [`ORIGIN`], at `origin`.
    fn follow(&self, origin: &Path);
}

/// The origin's address in a prepared clone, which [`Repo::follow`] replaces in each copy.
pub const ORIGIN: &str = "the-origin-s-path";

impl Repo for Path {
    fn init(&self, branch: &str) {
        static EMPTY: Prepared = Prepared::new("empty", |folder| {
            folder.run(&["init", "-q"]);
            Ok(())
        });
        let git = self.join(".git");
        fs::create_dir_all(self).expect("the repository's folder");
        EMPTY.copy_part(".git", &git).expect("the repository");
        fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n"))
            .expect("the branch");
    }

    fn copy_to(&self, to: &Path) {
        Folder(self).copy(to).expect("the copy's folder");
    }

    fn follow(&self, origin: &Path) {
        let config = self.join(".git/config");
        let text = fs::read_to_string(&config).expect("the clone's configuration");
        let followed = text.replace(ORIGIN, &origin.display().to_string());
        assert_ne!(followed, text, "no prepared clone's configuration: {text}");
        fs::write(&config, followed).expect("the clone's configuration");
    }

    fn git(&self, args: &[&str]) -> Result<String> {
        let done = store::command(self).args(args).output().expect("git runs");
        if !done.status.success() {
            return Err(GitHubError::Failed {
                command: format!("git {}", args.join(" ")),
                stderr: String::from_utf8_lossy(&done.stderr).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

impl FakeGitHub {
    /// It, whose first read of the PRs' states answers as every later one.
    pub fn answering_at_start(self) -> FakeGitHub {
        FakeGitHub {
            settled_first: Mutex::default(),
            ..self
        }
    }

    /// It, whose first read of the PRs' states fails.
    pub fn silent_at_start(self) -> FakeGitHub {
        FakeGitHub {
            failing_once: Mutex::new([Batch::Settlements].into()),
            ..self.answering_at_start()
        }
    }

    /// A fake that holds nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// A fake whose parents, compares and containment are read from the local repository at `repo`.
    pub fn cloned(repo: impl Into<PathBuf>) -> Self {
        Self {
            clone: Some(repo.into()),
            ..Self::new()
        }
    }

    /// Adds the open PR at `url` with head `head`, based on `TRUNK`, changing `files`.
    pub fn add(&mut self, url: &str, head: &str, files: &[&str]) {
        let reference: PullRequestRef = url.parse().expect("a PR link");
        let mut pr = opened(reference, head);
        pr.base = TRUNK.into();
        pr.base_sha = Some(commit_id(BASE_TIP));
        pr.changed_count = files.len() as u64;
        self.prs.insert(url.to_owned(), pr);
        self.files.insert(
            url.to_owned(),
            files.iter().map(|f| (*f).to_owned()).collect(),
        );
    }

    /// The number of PR reads, one for each batch of bases.
    pub fn pulls(&self) -> usize {
        self.pull_reads.load(Ordering::Relaxed)
    }

    /// The number of reads recorded.
    pub fn reads(&self) -> usize {
        self.asked.lock().whole().len()
    }

    /// The calls of [`GitHub`] since this was last asked, by the read's name.
    pub fn take_calls(&self) -> BTreeMap<&'static str, Called> {
        mem::take(&mut *self.called.lock().whole())
    }

    /// Counts a call of `read` about `items` pull requests, or 1 for a call about anything else.
    fn called(&self, read: &'static str, items: usize) {
        let mut called = self.called.lock().whole();
        let called = called.entry(read).or_default();
        called.calls += 1;
        called.items += items;
        called
            .whys
            .extend(Reason::here().map(|why| why.to_string()));
    }

    /// How often `asked` was read.
    pub fn count(&self, asked: &Asked) -> usize {
        self.asked
            .lock()
            .whole()
            .iter()
            .filter(|a| *a == asked)
            .count()
    }

    /// Holds `read` until each [`Together`] naming it has its count in flight; an error when one waited in vain.
    fn arrive(&self, read: Read) -> Result<()> {
        for together in self
            .together
            .iter()
            .filter(|together| together.reads.contains(&read))
        {
            if !together.arrive() {
                return Err(GitHubError::Failed {
                    command: format!("{read:?}"),
                    stderr: format!(
                        "asked alone: {} reads were to be in flight at once",
                        together.count
                    ),
                });
            }
        }
        Ok(())
    }

    /// Records a read; the local repository, when there is one, once `fail_after` reads answered fails it.
    fn read(&self, asked: Asked) -> Result<Option<&Path>> {
        let mut log = self.asked.lock().whole();
        log.push(asked);
        if self.fail_after.is_some_and(|n| log.len() > n) {
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "HTTP 502".into(),
            });
        }
        Ok(self.clone.as_deref())
    }

    /// How CI stands on each PR at the `nth` read.
    fn ci_at(&self, nth: usize) -> &BTreeMap<String, Ci> {
        self.ci_first
            .as_ref()
            .filter(|_| nth == 0)
            .unwrap_or(&self.ci)
    }

    /// The base branch of `pr` and its tip: its branch's own where `pr` names none.
    fn base(&self, pr: &PullRequest) -> Base {
        Base {
            branch: pr.base.clone(),
            tip: pr.base_sha.clone().unwrap_or_else(|| self.tip(&pr.base)),
        }
    }

    /// The parents of `sha`: the ones a test gave, or else the clone's; none without either.
    fn parents_at(&self, sha: &Sha) -> Result<Vec<Sha>> {
        match (self.parents_of.get(sha.as_str()), &self.clone) {
            (Some(parents), _) => parents.iter().map(|sha| Self::sha(sha)).collect(),
            (None, Some(repo)) => {
                let line =
                    repo.git(&["rev-list", "--parents", "-n", "1", sha.as_str()])?;
                line.split_whitespace().skip(1).map(Self::sha).collect()
            }
            (None, None) => Ok(Vec::new()),
        }
    }

    /// The tip of `branch` in the clone; [`BASE_TIP`] without one.
    fn tip(&self, branch: &str) -> Sha {
        let clone = self.clone.as_deref();
        commit_id(&clone.map_or_else(
            || BASE_TIP.to_owned(),
            |repo| repo.run(&["rev-parse", &format!("refs/heads/{branch}")]),
        ))
    }

    fn ancestor(repo: &Path, older: &str, newer: &str) -> bool {
        repo.git(&["merge-base", "--is-ancestor", older, newer])
            .is_ok()
    }

    fn rev(repo: &Path, name: &str) -> Result<String> {
        Ok(repo.git(&["rev-parse", name])?.trim().to_owned())
    }

    /// GitHub's compare computed from the local repository: the merge base to the head, renames found.
    fn compare_local(repo: &Path, base: &str, head: &str) -> Result<Compare> {
        let (base, head) = (Self::rev(repo, base)?, Self::rev(repo, head)?);
        let fork = repo.git(&["merge-base", &base, &head])?.trim().to_owned();
        let raw =
            repo.git(&["diff", "--raw", "--no-abbrev", "-z", "-M", &fork, &head])?;
        let raw: Vec<&str> = raw.split('\0').collect();
        let mut files = Vec::new();
        let mut i = 0;
        while i + 1 < raw.len() {
            let letter = raw[i]
                .split_whitespace()
                .last()
                .and_then(|s| s.chars().next())
                .unwrap_or('M');
            let count = if letter == 'R' { 2 } else { 1 };
            // `:<old mode> <new mode> <old blob> <new blob> <letter>`; a removed file's blob is its old one.
            let side = if letter == 'D' { 2 } else { 3 };
            let blob = raw[i].split_whitespace().nth(side).unwrap_or_default();
            let paths = &raw[i + 1..i + 1 + count];
            i += count + 1;
            let mut args = vec!["diff", "-M", &fork, &head, "--"];
            args.extend(paths.iter().copied());
            let text = repo.git(&args)?;
            let hunks = text
                .find("\n@@")
                .map(|at| text[at + 1..].trim_end_matches('\n').to_owned());
            let changes = hunks
                .as_deref()
                .unwrap_or("")
                .split('\n')
                .filter(|l| l.starts_with(['+', '-']))
                .count();
            files.push(FileDiff {
                filename: paths[count - 1].to_owned(),
                status: Self::status(letter).to_owned(),
                previous_filename: (letter == 'R').then(|| paths[0].to_owned()),
                blob: Some(blob.to_owned()),
                patch: hunks,
                changes: changes as u64,
            });
        }
        Ok(Compare {
            files,
            merge_base: fork,
        })
    }

    /// GitHub's file status by `git diff --raw`'s letter.
    fn status(letter: char) -> &'static str {
        match letter {
            'A' => "added",
            'D' => "removed",
            'R' => "renamed",
            'T' => "changed",
            _ => "modified",
        }
    }

    /// The commit `text` names, which a suite set or git printed.
    fn sha(text: &str) -> Result<Sha> {
        text.parse().map_err(|_| GitHubError::Shape {
            what: "a sha".into(),
            answer: text.to_owned(),
        })
    }

    /// GitHub's refusal of a thing it does not hold, for the read of `what`.
    fn none(what: String) -> GitHubError {
        GitHubError::Failed {
            command: what,
            stderr: "gh: Not Found (HTTP 404)".into(),
        }
    }

    /// Comments `note` on the conversation of the PR at `url`, in place of the comment whose page it has.
    pub fn say(&self, url: &str, note: Note) {
        let mut conversations = self.conversations.lock().whole();
        let said = conversations.entry(url.to_owned()).or_default();
        match said.iter_mut().find(|old| old.url == note.url) {
            Some(old) => *old = note,
            None => said.push(note),
        }
    }

    /// The comments on `pr`, oldest first.
    fn said(&self, pr: &PullRequestRef) -> Vec<Note> {
        self.conversation_reads.fetch_add(1, Ordering::Relaxed);
        let conversations = self.conversations.lock().whole();
        conversations
            .get(&pr.to_string())
            .cloned()
            .unwrap_or_default()
    }

    /// The PRs `batch` last asked about, lowercase; empty if it never ran.
    pub fn batched(&self, batch: Batch) -> Vec<String> {
        let batched = self.batched.lock().whole();
        batched.get(&batch).cloned().unwrap_or_default()
    }

    fn by_pr<T: Clone>(
        &self,
        batch: Batch,
        map: &BTreeMap<String, T>,
        prs: &[PullRequestRef],
    ) -> Result<Answers<T>> {
        self.arrive(Read::Batch(batch))?;
        let known = map
            .iter()
            .filter_map(|(url, value)| Some((url.parse().ok()?, value)));
        let found = known.filter(|(pr, _)| prs.contains(pr));
        let asked = prs.iter().map(ToString::to_string).collect();
        let mut batched = self.batched.lock().whole();
        batched.insert(batch, asked);
        drop(batched);
        self.fails(batch)?;
        let paused = |owner: &str| self.paused.iter().any(|account| account == owner);
        let (unread, read): (Vec<_>, Vec<_>) =
            prs.iter().cloned().partition(|pr| paused(pr.repo.owner()));
        if read.is_empty() && !unread.is_empty() {
            return Err(FakeGitHub::used_up());
        }
        let told = found
            .filter(|(pr, _)| read.contains(pr))
            .map(|(pr, value)| (pr, value.clone()))
            .collect();
        Ok(Answers::new(
            told,
            Unread::all(&unread, FakeGitHub::used_up()),
        ))
    }

    /// How `prs` merge now: a first answer once, else what a test set.
    fn merge_state_of(&self, prs: &[PullRequestRef]) -> Result<Answers<MergeState>> {
        let mut firsts = self.merge_states_first.lock().whole();
        let first = firsts.pop_front();
        drop(firsts);
        let since = self
            .since
            .lock()
            .whole()
            .as_ref()
            .map(|since| since.merges.clone());
        let first = first.or(since);
        self.by_pr(
            Batch::MergeStates,
            first.as_ref().unwrap_or(&self.merge_state),
            prs,
        )
    }

    /// Fails where `batch` is to fail, always or this once.
    fn fails(&self, batch: Batch) -> Result<()> {
        let once = self.failing_once.lock().whole().remove(&batch);
        if once || self.failing.contains(&batch) {
            return Err(GitHubError::Failed {
                command: format!("gh api graphql ({batch:?})"),
                stderr: "HTTP 502".to_owned(),
            });
        }
        Ok(())
    }
}

impl GitReads for FakeGitHub {
    fn commit(&self, _cwd: &Path, rev: &str) -> Result<Option<Sha>> {
        self.commits.get(rev).map(|sha| Self::sha(sha)).transpose()
    }

    fn pin_state(&self, _cwd: &Path, commit: &Sha) -> Result<PinState> {
        Ok(
            match (
                self.commits.contains_key(commit.as_str()),
                self.main.contains(commit.as_str()),
            ) {
                (false, _) => PinState::Unknown,
                (true, true) => PinState::Merged,
                (true, false) => PinState::Unmerged,
            },
        )
    }

    fn current_branch(&self, _cwd: &Path) -> Result<String> {
        Ok("feature".into())
    }
}

/// What an act starts on where GitHub shows nothing of it at `at`.
pub fn nothing_before(at: At) -> Before {
    Before {
        at,
        by: None,
        program: false,
        newest: None,
        approvals: Vec::new(),
        base: None,
        draft: false,
        pressed: false,
    }
}

/// What GitHub shows once somebody approved a PR.
#[derive(Clone, Debug)]
pub struct Since {
    /// The approval.
    pub review: GitHubReview,
    /// Each PR's merge state by its link.
    pub merges: BTreeMap<String, MergeState>,
    /// The head somebody pushed since; none while it is the one that was approved.
    pub pushed: Option<Sha>,
}

/// Each start of a merge is kept in [`FakeGitHub::merged`] and done, and each comment in [`FakeGitHub::comments`]; no other act
/// is.
impl Acting for FakeGitHub {
    fn before(
        &self,
        act: &Act,
        _: &Doer,
        pressed: bool,
    ) -> std::result::Result<Before, ActError> {
        if let Act::Merge { pr, .. } = act
            && !pressed
            && !self.unblocked
            && self.since.lock().whole().is_none()
            && let Some(merge) = self.merge_state.get(&pr.to_string())
            && merge.status == MergeStatus::Blocked
        {
            return Err(ActError::Stands("a rule holds it back".to_owned()));
        }
        Ok(Before {
            pressed,
            ..nothing_before(tasks::AT.parse().expect("the fixtures' time"))
        })
    }

    fn takes_back(
        &self,
        act: &Act,
        back: &TakenBack<'_>,
    ) -> std::result::Result<(), ActError> {
        let fits = |(undone, merged): &(String, At)| {
            *undone == back.undone.to_string()
                && back.said.is_none_or(|said| said >= *merged)
        };
        match act {
            Act::Merge { pr, .. }
                if self.reverts.get(&pr.to_string()).is_some_and(fits) =>
            {
                Ok(())
            }
            _ => Err(ActError::Stands("it is more than a revert".to_owned())),
        }
    }

    fn start(&self, act: &Act, _: &Doer, before: &Before) -> Seen {
        if let Act::Merge { pr, head, how, .. } = act {
            self.merged
                .lock()
                .whole()
                .push((pr.to_string(), head.to_string(), *how));
        }
        if let Act::Comment { pr, text, .. } = act {
            self.comments
                .lock()
                .whole()
                .push((pr.to_string(), text.clone()));
        }
        if self.is_silent.load(Ordering::SeqCst) {
            return Seen::Unknown {
                why: "no answer came".into(),
                until: None,
            };
        }
        self.seen(act, before, None)
    }

    fn seen(&self, act: &Act, _: &Before, _: Option<&str>) -> Seen {
        match act {
            Act::Merge { pr, .. } => Seen::Done {
                link: Some(pr.to_string()),
                by: None,
            },
            Act::Comment { pr, text, .. } => {
                let comments = self.comments.lock().whole();
                let mut numbered = (1..).zip(comments.iter());
                let is_it = |(_, (on, said)): &(u32, &(String, String))| {
                    *on == pr.to_string() && said == text
                };
                match numbered.find(is_it) {
                    Some((number, _)) => Seen::Done {
                        link: Some(format!("{pr}#issuecomment-{}", 1_000 + number)),
                        by: None,
                    },
                    None => Seen::NotDone {
                        why: "it is not there".into(),
                    },
                }
            }
            _ => Seen::NotDone {
                why: "the fake merges and comments alone".into(),
            },
        }
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

impl FakeGitHub {
    /// What an account whose limit is used up answers.
    fn used_up() -> GitHubError {
        GitHubError::Paused {
            left: Duration::from_secs(60 * 60),
        }
    }

    /// The request at `url` stands as the one at `other`: its checks, its merge, its files and who touched it.
    pub fn stands_as(&mut self, other: &str, url: &str) {
        fn same<T: Clone>(told: &mut BTreeMap<String, T>, other: &str, url: &str) {
            if let Some(stands) = told.get(other).cloned() {
                told.insert(url.to_owned(), stands);
            }
        }
        same(&mut self.ci, other, url);
        same(&mut self.merge_state, other, url);
        same(&mut self.activities, other, url);
        same(&mut self.files, other, url);
        same(&mut self.touched, other, url);
    }

    /// `pr` as the look number `nth` shows it.
    fn look(&self, nth: usize, pr: &PullRequestRef) -> Result<Option<Look>> {
        let (asked, url) = (slice::from_ref(pr), pr.to_string());
        let (mut merges, mut activities) = (
            self.merge_state_of(asked)?.whole()?,
            self.by_pr(Batch::Activity, &self.activities, asked)?
                .whole()?,
        );
        let (Some(merge), Some(activity), Some(ci)) = (
            merges.remove(pr),
            activities.remove(pr),
            self.ci_at(nth).get(&url),
        ) else {
            return Ok(None);
        };
        let pushed = self
            .since
            .lock()
            .whole()
            .as_ref()
            .and_then(|since| since.pushed.clone());
        let head = pushed
            .unwrap_or_else(|| self.looked_heads.get(nth).unwrap_or(&ci.head).clone());
        let base = self.prs.get(&url).map_or_else(
            || Base {
                branch: ci.base.clone(),
                tip: commit_id(BASE_TIP),
            },
            |pr| self.base(pr),
        );
        let parents = self.parents_at(&head)?;
        let tips = Tips {
            base,
            head,
            parents,
        };
        let issue = self.issue_texts.get(&url).cloned();
        Ok(Some(Look {
            merge,
            activity,
            text: Some(issue.and_then(|issue| issue.body).unwrap_or_default()),
            tips,
        }))
    }
}

impl GitHub for FakeGitHub {
    fn pull_request(
        &self,
        pr: Option<&str>,
        _repo: Option<&RepoName>,
        _cwd: &Path,
    ) -> Result<PullRequest> {
        self.called("pull_request", 1);
        self.pull_reads.fetch_add(1, Ordering::Relaxed);
        let asked = pr.and_then(|pr| self.prs.get(pr)).cloned();
        let mut found = asked.ok_or_else(|| Self::none(format!("no PR {pr:?}")))?;
        found.draft |= self.drafts.contains(&found.reference.to_string());
        Ok(found)
    }

    fn search(
        &self,
        kind: SearchKind,
        _owners: &[&str],
        flags: &[&str],
    ) -> Result<Vec<SearchHit>> {
        self.called("search", 1);
        self.arrive(Read::Search)?;
        let flags = flags.join(" ");
        if self.unsearched.contains(&flags) {
            return Err(GitHubError::Failed {
                command: format!("gh search {flags}"),
                stderr: "HTTP 422".to_owned(),
            });
        }
        Ok(self.found.get(&(kind, flags)).cloned().unwrap_or_default())
    }

    fn activity(&self, prs: &[PullRequestRef]) -> Result<Answers<Activity>> {
        self.called("activity", prs.len());
        self.by_pr(Batch::Activity, &self.activities, prs)
    }

    fn touched(&self, pr: &PullRequestRef) -> Result<Touched> {
        self.called("touched", 1);
        let touched = self.touched.get(&pr.to_string()).cloned();
        touched.ok_or_else(|| Self::none(format!("nobody touched {pr}")))
    }

    fn head_record(&self, pr: &PullRequestRef) -> Result<HeadRecord> {
        self.called("head_record", 1);
        let record = self.records.get(&pr.to_string()).cloned();
        record.ok_or_else(|| Self::none(format!("no record of {pr}")))
    }

    fn checks(&self, prs: &[PullRequestRef]) -> Result<Answers<Ci>> {
        self.called("checks", prs.len());
        let meanwhile = self.while_checking.lock().whole().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let ci = self.ci_at(self.checks_asked.fetch_add(1, Ordering::Relaxed));
        self.by_pr(Batch::Checks, ci, prs)
    }

    fn merge_states(&self, prs: &[PullRequestRef]) -> Result<Answers<MergeState>> {
        self.called("merge_states", prs.len());
        self.merge_state_of(prs)
    }

    /// The ends of each of `prs`, a PR with no tip given at its branch's own. One whose parents nobody tells is left
    /// out.
    fn tips(&self, prs: &[PullRequestRef]) -> Result<Answers<Tips>> {
        self.called("tips", prs.len());
        self.pull_reads.fetch_add(1, Ordering::Relaxed);
        let asked = self
            .prs
            .iter()
            .filter(|(_, pr)| prs.contains(&pr.reference));
        let tips = asked.filter_map(|(url, pr)| {
            let head = pr.head_sha.clone();
            let parents = self.parents_at(&head).ok()?;
            let base = self.base(pr);
            Some((
                url.clone(),
                Tips {
                    base,
                    head,
                    parents,
                },
            ))
        });
        self.by_pr(Batch::Tips, &tips.collect(), prs)
    }

    /// The paths of each of `prs` whose files a test gave, but for one with a rename.
    fn changed_paths(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<Answers<Option<Vec<String>>>> {
        self.called("changed_paths", prs.len());
        let paths = self.files.iter().map(|(url, files)| {
            (
                url.clone(),
                (!files.iter().any(|path| self.renamed.contains_key(path)))
                    .then(|| files.clone()),
            )
        });
        self.by_pr(Batch::ChangedPaths, &paths.collect(), prs)
    }

    fn heads(&self, prs: &[PullRequestRef]) -> Result<Answers<Head>> {
        self.called("heads", prs.len());
        self.by_pr(Batch::Heads, &self.head_states, prs)
    }

    fn pr_states(&self, prs: &[PullRequestRef]) -> Result<Answers<PrState>> {
        self.called("pr_states", prs.len());
        self.by_pr(Batch::PrStates, &self.states, prs)
    }

    fn looks(&self, prs: &[PullRequestRef]) -> Result<Answers<Look>> {
        self.called("looks", prs.len());
        let meanwhile = self.while_looking.lock().whole().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let nth = self.looks_asked.fetch_add(1, Ordering::Relaxed);
        let (mut looks, mut unread, mut paused) = (ByPr::new(), Unread::default(), None);
        for pr in prs {
            match self.look(nth, pr) {
                Err(error) if error.limited() => {
                    unread
                        .extend(Unread::all(slice::from_ref(pr), FakeGitHub::used_up()));
                    paused = Some(error);
                }
                look => looks.extend(look?.map(|look| (pr.clone(), look))),
            }
        }
        match paused {
            Some(error) if unread.prs().count() == prs.len() => Err(error),
            _ => Ok(Answers::new(looks, unread)),
        }
    }

    fn settlements(&self, prs: &[PullRequestRef]) -> Result<Answers<Settlement>> {
        self.called("settlements", prs.len());
        let meanwhile = self.while_settling.lock().whole().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let first = self.settled_first.lock().whole().take();
        self.by_pr(
            Batch::Settlements,
            first.as_ref().unwrap_or(&self.settled),
            prs,
        )
    }

    fn changed_files(&self, pr: &PullRequest) -> Result<Vec<String>> {
        self.called("changed_files", 1);
        let url = pr.reference.to_string();
        self.files
            .get(&url)
            .cloned()
            .ok_or_else(|| Self::none(format!("no files of {url}")))
    }

    fn pr_files(&self, pr: &PullRequestRef) -> Result<Vec<FileDiff>> {
        self.called("pr_files", 1);
        let meanwhile = self.while_listing.lock().whole().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        self.file_reads.fetch_add(1, Ordering::Relaxed);
        self.arrive(Read::Files)?;
        let url = pr.to_string();
        let files = self
            .files
            .get(&url)
            .ok_or_else(|| Self::none(format!("no files of {url}")))?;
        if files.len() >= PR_FILES {
            return Err(GitHubError::Capped {
                what: url,
                listed: files.len(),
                cap: PR_FILES,
            });
        }
        Ok(files
            .iter()
            .map(|path| {
                let previous = self.renamed.get(path).cloned();
                FileDiff {
                    filename: path.clone(),
                    status: match previous {
                        Some(_) => "renamed",
                        None if self.removed.contains(path) => "removed",
                        None => "modified",
                    }
                    .into(),
                    previous_filename: previous,
                    blob: None,
                    patch: self.patches.get(path).cloned(),
                    changes: self.changes.get(path).copied().unwrap_or(1),
                }
            })
            .collect())
    }

    fn parents(&self, _repo: &RepoName, sha: &Sha) -> Result<Vec<Sha>> {
        self.called("parents", 1);
        if self.parents_fail {
            self.read(Asked::Parents(sha.to_string()))?;
            return Err(GitHubError::Failed {
                command: "gh api".into(),
                stderr: "HTTP 502".into(),
            });
        }
        self.read(Asked::Parents(sha.to_string()))?;
        self.parents_at(sha)
    }

    fn compare(&self, repo: &RepoName, base: &str, head: &str) -> Result<Compare> {
        self.called("compare", 1);
        let local = self.read(Asked::Compare(
            repo.to_string(),
            base.to_owned(),
            head.to_owned(),
        ))?;
        self.arrive(Read::Compare)?;
        if let Some(compare) = self
            .compares
            .get(&(base.to_owned(), head.to_owned()))
            .or(self.compare_any.as_ref())
        {
            if compare.files.len() >= COMPARE_FILES {
                return Err(GitHubError::Capped {
                    what: format!("{repo}'s compare of {base} with {head}"),
                    listed: compare.files.len(),
                    cap: COMPARE_FILES,
                });
            }
            return Ok(compare.clone());
        }
        match local {
            Some(local) => Self::compare_local(local, base, head),
            None => Err(Self::none(format!(
                "no compare of {base} with {head} in {repo}"
            ))),
        }
    }

    fn known(&self, _: &RepoName, commits: &BTreeSet<Sha>) -> Result<BTreeSet<Sha>> {
        self.called("known", commits.len());
        if self.untold {
            return Err(Self::none("the commits".to_owned()));
        }
        Ok(self.known.intersection(commits).cloned().collect())
    }

    fn carriers(
        &self,
        repo: &RepoName,
        commits: &BTreeSet<Sha>,
    ) -> Result<BTreeMap<Sha, Vec<Carrier>>> {
        let known = self.known(repo, commits)?.into_iter();
        let of = |commit: &Sha| self.carriers.get(commit).cloned().unwrap_or_default();
        Ok(known.map(|commit| (commit.clone(), of(&commit))).collect())
    }

    fn contains(&self, repo: &RepoName, ancestor: &Sha, head: &str) -> Result<bool> {
        self.called("contains", 1);
        self.arrive(Read::Contains)?;
        let local = self.read(Asked::Contains(
            repo.to_string(),
            ancestor.to_string(),
            head.to_owned(),
        ))?;
        if self
            .holds
            .contains(&(repo.to_string(), ancestor.to_string(), head.to_owned()))
        {
            return Ok(true);
        }
        if self
            .lacks
            .contains(&(repo.to_string(), ancestor.to_string(), head.to_owned()))
        {
            return Ok(false);
        }
        match local {
            Some(local) => Ok(Self::ancestor(
                local,
                &Self::rev(local, ancestor.as_str())?,
                &Self::rev(local, head)?,
            )),
            None => Err(Self::none(format!(
                "no compare of {ancestor} with {head} in {repo}"
            ))),
        }
    }

    fn ahead(&self, repo: &RepoName, base: &Sha, head: &str) -> Result<u64> {
        self.called("ahead", 1);
        let of = (repo.to_string(), base.to_string(), head.to_owned());
        self.read(Asked::Ahead(of.0.clone(), of.1.clone(), of.2.clone()))?;
        let ahead = self.aheads.get(&of).copied();
        ahead.ok_or_else(|| {
            Self::none(format!("no compare of {base} with {head} in {repo}"))
        })
    }

    fn merge_base(&self, repo: &RepoName, base: &str, head: &str) -> Result<Sha> {
        self.called("merge_base", 1);
        let local = self.read(Asked::MergeBase(
            repo.to_string(),
            base.to_owned(),
            head.to_owned(),
        ))?;
        if let Some(compare) = self
            .compares
            .get(&(base.to_owned(), head.to_owned()))
            .or(self.compare_any.as_ref())
        {
            return Self::sha(&compare.merge_base);
        }
        match local {
            Some(local) => Self::sha(local.git(&["merge-base", base, head])?.trim()),
            None => Err(Self::none(format!(
                "no compare of {base} with {head} in {repo}"
            ))),
        }
    }

    fn pr_commits(&self, pr: &PullRequestRef) -> Result<Vec<Sha>> {
        self.called("pr_commits", 1);
        let url = pr.to_string();
        let head = self
            .prs
            .get(&url)
            .ok_or_else(|| Self::none(format!("no PR {url}")))?;
        let mut commits = self.older.get(&url).cloned().unwrap_or_default();
        commits.push(head.head_sha.clone());
        Ok(commits)
    }

    fn merged_below(&self, _pr: &PullRequestRef) -> Result<Vec<Merged>> {
        self.called("merged_below", 1);
        Ok(self.landed.clone())
    }

    fn reviews(&self, pr: &PullRequestRef) -> Result<Vec<GitHubReview>> {
        self.called("reviews", 1);
        let mut reviews = self
            .posted
            .get(&pr.to_string())
            .cloned()
            .unwrap_or_default();
        reviews.extend(
            self.since
                .lock()
                .whole()
                .as_ref()
                .map(|since| since.review.clone()),
        );
        Ok(reviews)
    }

    fn by_insider(&self, _: &PullRequestRef, posted: PostId) -> Result<bool> {
        self.called("by_insider", 1);
        self.writer_reads.fetch_add(1, Ordering::Relaxed);
        self.fails(Batch::Writer)?;
        let insider = self.by_insiders.get(&posted).copied();
        insider.ok_or_else(|| GitHubError::Failed {
            command: "gh api".into(),
            stderr: "Not Found (HTTP 404)".into(),
        })
    }

    fn conversation(&self, pr: &PullRequestRef) -> Result<Vec<Note>> {
        self.called("conversation", 1);
        Ok(self.said(pr))
    }

    fn inline(&self, pr: &PullRequestRef) -> Result<Vec<Spoken>> {
        self.called("inline", 1);
        Ok(self
            .inline
            .get(&pr.to_string())
            .cloned()
            .unwrap_or_default())
    }

    fn pr_text(&self, pr: &PullRequestRef) -> Result<PrText> {
        self.called("pr_text", 1);
        if !self.prs.contains_key(&pr.to_string()) {
            return Err(Self::none(format!("no PR {pr}")));
        }
        let mut texts = PrText::default();
        for note in self.said(pr) {
            texts.add(
                note.member || (note.bot && note.author.is_app()),
                &note.text,
            );
        }
        Ok(texts)
    }

    fn repo_default_branch(&self, _repo: &RepoName) -> Result<String> {
        self.called("repo_default_branch", 1);
        match self.unnamed.load(Ordering::Relaxed) {
            true => Err(FakeGitHub::none("the default branch".to_owned())),
            false => Ok(TRUNK.into()),
        }
    }

    fn branch_checks(&self, repo: &RepoName, branch: &str) -> Result<BranchChecks> {
        self.called("branch_checks", 1);
        let last = self
            .branch_checks
            .get(&[repo.to_string(), branch.to_owned()]);
        Ok(last.cloned().unwrap_or_default())
    }

    fn guarded(&self, _repo: &RepoName, branch: &str) -> Result<bool> {
        self.called("guarded", 1);
        Ok(self.guarded.contains(branch))
    }

    fn open_pr(&self, repo: &RepoName, branch: &str) -> Result<Option<PullRequestRef>> {
        self.called("open_pr", 1);
        let open = self
            .prs
            .values()
            .filter(|pr| pr.state == PrState::Open && pr.head_branch == branch);
        Ok(open
            .map(|pr| pr.reference.clone())
            .find(|pr| pr.repo == *repo))
    }

    fn head_runs(&self, repo: &RepoName, sha: &Sha) -> Result<Vec<ActionsRun>> {
        self.called("head_runs", 1);
        Ok(self
            .head_runs_at
            .get(&(repo.to_string(), sha.to_string()))
            .cloned()
            .unwrap_or_default())
    }

    fn run_stand(&self, run: &RunRef) -> Result<RunStand> {
        self.called("run_stand", 1);
        let first = self.run_first.lock().whole().take();
        first
            .or_else(|| self.run_stands.get(&run.to_string()).cloned())
            .ok_or_else(|| Self::none(format!("no {run}")))
    }

    fn run_jobs(&self, repo: &RepoName, run: u64) -> Result<Vec<u64>> {
        self.called("run_jobs", 1);
        self.jobs
            .get(&(repo.to_string(), run))
            .cloned()
            .ok_or_else(|| Self::none(format!("no jobs of run {run} in {repo}")))
    }

    fn job_attempts(&self, repo: &RepoName, run: u64) -> Result<Vec<JobAttempt>> {
        self.called("job_attempts", 1);
        Ok(self
            .attempts
            .get(&(repo.to_string(), run))
            .cloned()
            .unwrap_or_default())
    }

    fn job_log(&self, repo: &RepoName, job: u64) -> Result<String> {
        self.called("job_log", 1);
        self.logs
            .get(&(repo.to_string(), job))
            .cloned()
            .ok_or_else(|| Self::none(format!("no log of job {job} in {repo}")))
    }

    fn runs(
        &self,
        repo: &RepoName,
        workflow: &str,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Vec<WorkflowRun>> {
        self.called("runs", 1);
        let asked = [
            repo.to_string().as_str(),
            workflow,
            event,
            branch.unwrap_or_default(),
        ]
        .map(str::to_owned);
        if self.gone_workflows.lock().whole().contains(workflow) {
            // As a read over a connection tells it, which the daemon makes.
            return Err(GitHubError::Refused {
                what: format!("the runs of {workflow}"),
                status: 404,
                message: "Not Found".to_owned(),
            });
        }
        let runs = self.workflow_runs.lock().whole();
        Ok(runs.get(&asked).cloned().unwrap_or_default())
    }

    fn queued_runs(
        &self,
        repo: &RepoName,
        workflow: &str,
        branch: &str,
    ) -> Result<Vec<WorkflowRun>> {
        self.runs(repo, workflow, "merge_group", Some(branch))
    }

    fn workflow_run(&self, run: &RunRef, workflow: &str) -> Result<WorkflowRun> {
        self.called("workflow_run", 1);
        let kept = self.followed_runs.lock().whole();
        let found = kept
            .get(&run.to_string())
            .filter(|kept| kept.workflow == workflow);
        found
            .cloned()
            .ok_or_else(|| Self::none(format!("no {run}")))
    }

    fn built(&self, file: &Path, commit: &Commit, workflow: &str) -> Result<()> {
        self.called("built", 1);
        if self.signed_out {
            return Err(GitHubError::SignedOut {
                command: "gh attestation verify".to_owned(),
            });
        }
        let content =
            fs::read(file).map_err(|e| Self::none(format!("{}: {e}", file.display())))?;
        match self.built_of.get(&content) {
            Some((of, by)) if of == commit && by == workflow => Ok(()),
            Some((of, by)) => Err(Self::none(format!("a record of {of} by {by}"))),
            None => Err(Self::none("no record".to_owned())),
        }
    }

    fn opened_by(&self, repo: &RepoName, author: &str) -> Result<Vec<Opened>> {
        self.called("opened_by", 1);
        let opened = self.opened.get(&(repo.to_string(), author.to_owned()));
        opened
            .cloned()
            .ok_or_else(|| Self::none(format!("no pull requests of {author} in {repo}")))
    }

    fn repositories(&self, owner: &str) -> Result<Vec<RepoName>> {
        self.called("repositories", 1);
        if self.paused.contains(owner) {
            return Err(Self::used_up());
        }
        let named = self.repositories_of.get(owner).cloned();
        named.ok_or_else(|| Self::none(format!("no account {owner}")))
    }

    fn open_pulls(&self, repo: &RepoName) -> Result<Vec<OpenPull>> {
        self.called("open_pulls", 1);
        if self.paused.contains(repo.owner()) {
            return Err(Self::used_up());
        }
        if self.hidden.contains(repo) {
            return Err(Self::none(format!("no repository {repo}")));
        }
        self.open_told.fetch_add(1, Ordering::Relaxed);
        let repo = repo.to_string();
        let now = self
            .open_now
            .lock()
            .expect("the requests")
            .get(&repo)
            .cloned();
        Ok(now
            .or_else(|| self.open_in.get(&repo).cloned())
            .unwrap_or_default())
    }

    fn open_heads(
        &self,
        repos: &[RepoName],
    ) -> BTreeMap<RepoName, Result<Vec<OpenHead>>> {
        self.called("open_heads", repos.len());
        let told = repos.iter().map(|repo| {
            if self.paused.contains(repo.owner()) {
                return (repo.clone(), Err(Self::used_up()));
            }
            if self.hidden.contains(repo) {
                let none = Self::none(format!("no repository {repo}"));
                return (repo.clone(), Err(none));
            }
            let open = self.open_in.get(&repo.to_string());
            let heads = open.into_iter().flatten().filter_map(|one| {
                Some(OpenHead {
                    pr: one.pr.clone(),
                    head: one.commits.last()?.clone(),
                    base: one.base.clone(),
                    draft: one.draft,
                })
            });
            (repo.clone(), Ok(heads.collect()))
        });
        told.collect()
    }

    fn newest(&self, repo: &RepoName) -> Result<Vec<Headline>> {
        self.called("newest", 1);
        Ok(self
            .newest_in
            .get(&repo.to_string())
            .cloned()
            .unwrap_or_default())
    }

    fn merged(
        &self,
        repo: &RepoName,
        head: &str,
        after: Option<&Sha>,
    ) -> Result<Vec<Landed>> {
        self.called("merged", 1);
        let commits = self
            .merged_in
            .get(&repo.to_string())
            .cloned()
            .unwrap_or_default();
        Ok(commits
            .into_iter()
            .skip_while(|one| {
                !head.starts_with("refs/heads/") && one.commit.as_str() != head
            })
            .take_while(|merged| Some(&merged.commit) != after)
            .collect())
    }

    fn annotations(&self, _repo: &RepoName, _check_run: u64) -> Result<Vec<Annotation>> {
        self.called("annotations", 1);
        Ok(Vec::new())
    }

    fn file_texts(
        &self,
        repo: &RepoName,
        paths: &[&str],
        git_ref: &str,
    ) -> Result<HashMap<String, Option<String>>> {
        self.called("file_texts", paths.len());
        let asked: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        self.read(Asked::FileTexts(
            repo.to_string(),
            asked.clone(),
            git_ref.to_owned(),
        ))?;
        let text = |path: String| {
            let text =
                self.texts
                    .get(&(repo.to_string(), path.clone(), git_ref.to_owned()));
            (path, text.cloned())
        };
        Ok(asked.into_iter().map(text).collect())
    }

    fn published(&self, release: &ReleaseRef) -> Result<bool> {
        self.called("published", 1);
        self.read(Asked::Published(release.clone()))?;
        if self.hidden.contains(&release.repo) {
            let repo = release.repo.clone();
            return Err(GitHubError::Unreadable { repo });
        }
        Ok(self.published.contains(release))
    }

    fn issues(&self, repo: &RepoName, label: &str, creator: &str) -> Result<Vec<Issue>> {
        self.called("issues", 1);
        let first = self.issues_first.lock().whole().take();
        let key = (repo.to_string(), label.to_owned(), creator.to_owned());
        Ok(
            first
                .unwrap_or_else(|| self.issues_of.get(&key).cloned().unwrap_or_default()),
        )
    }

    fn issue_text(&self, issue: &PullRequestRef) -> Result<IssueText> {
        self.called("issue_text", 1);
        let text = self.issue_texts.get(&issue.to_string()).cloned();
        text.ok_or_else(|| Self::none(format!("no issue {issue}")))
    }
}

/// One answer of a scripted `gh`: what it prints, its exit code, and how long it waits first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// What it prints on stdout.
    pub stdout: String,
    /// What it prints on stderr.
    pub stderr: String,
    /// Its exit code.
    pub code: i32,
    /// Seconds it sleeps instead of answering, as a hung call does.
    pub hang: Option<u32>,
}

impl Answer {
    /// A call that prints `stdout` and exits 0.
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            stdout: stdout.into(),
            ..Self::default()
        }
    }

    /// A call that prints `stderr` and exits 1.
    pub fn failed(stderr: impl Into<String>) -> Self {
        Self {
            stderr: stderr.into(),
            code: 1,
            ..Self::default()
        }
    }

    /// A call that answers nothing for `seconds`.
    pub fn hung(seconds: u32) -> Self {
        Self {
            hang: Some(seconds),
            ..Self::default()
        }
    }
}

/// A `gh` program in a folder of its own: call N prints answer N, the last answer repeating, and records its
/// arguments and the body it is handed.
pub struct ScriptedGh {
    dir: TempDir,
}

/// The script: takes the first number whose file no other call has made, so that calls at the same moment get one each;
/// keeps its arguments NUL-separated and its body, then answers.
const SCRIPT: &str = r#"#!/bin/sh
d=$(dirname "$0")
n=1
until (set -C; : > "$d/call.$n") 2> /dev/null; do
    [ -e "$d/call.$n" ] || exit 1
    n=$((n + 1))
done
for a in "$@"; do printf '%s\0' "$a"; done > "$d/call.$n"
printf '%s' "$GH_TOKEN" > "$d/token.$n"
case "$*" in *"--input -") cat > "$d/body.$n" ;; esac
[ -f "$d/out.$n" ] || n=$(cat "$d/last")
[ -f "$d/hang.$n" ] && exec sleep "$(cat "$d/hang.$n")"
cat "$d/out.$n"
cat "$d/err.$n" >&2
exit "$(cat "$d/code.$n")"
"#;

impl ScriptedGh {
    /// A `gh` giving `answers` in order.
    pub fn new(answers: &[Answer]) -> Self {
        let dir = TempDir::new().expect("a temporary folder");
        let at = |name: String| dir.path().join(name);
        let write = |name: String, text: &str| {
            fs::write(at(name), text).expect("a writable temporary folder")
        };
        write("last".into(), &answers.len().to_string());
        for (n, answer) in answers.iter().enumerate().map(|(i, a)| (i + 1, a)) {
            write(format!("out.{n}"), &answer.stdout);
            write(format!("err.{n}"), &answer.stderr);
            write(format!("code.{n}"), &answer.code.to_string());
            if let Some(seconds) = answer.hang {
                write(format!("hang.{n}"), &seconds.to_string());
            }
        }
        at("gh".into())
            .stand_in(SCRIPT)
            .expect("an executable script");
        Self { dir }
    }

    /// The program's path.
    pub fn path(&self) -> PathBuf {
        self.dir.path().join("gh")
    }

    /// The live reads through this `gh`.
    pub fn gh(&self) -> Gh {
        Gh::new(self.path())
    }

    /// The body call `n`, counted from 1, was handed.
    pub fn body(&self, n: usize) -> String {
        fs::read_to_string(self.dir.path().join(format!("body.{n}")))
            .expect("a call with a body")
    }

    /// The token each call ran with, in order; empty for one on the login `gh` holds.
    pub fn tokens(&self) -> Vec<String> {
        (1..=self.count())
            .map(|n| {
                fs::read_to_string(self.dir.path().join(format!("token.{n}")))
                    .unwrap_or_default()
            })
            .collect()
    }

    /// How many calls it answered.
    fn count(&self) -> usize {
        let made = |n: &usize| self.dir.path().join(format!("call.{n}")).exists();
        (1..).take_while(made).count()
    }

    /// The query of call `n`, counted from 0: its last argument.
    pub fn query(&self, n: usize) -> String {
        self.calls()[n].last().cloned().expect("the query")
    }

    /// How many calls write.
    pub fn writes(&self) -> usize {
        let writes = |call: &Vec<String>| call.iter().any(|arg| arg == "-X");
        self.calls().iter().filter(|call| writes(call)).count()
    }

    /// The arguments of each call, in order.
    pub fn calls(&self) -> Vec<Vec<String>> {
        (1..=self.count())
            .map(|n| {
                let raw = fs::read_to_string(self.dir.path().join(format!("call.{n}")))
                    .unwrap_or_default();
                raw.split_terminator('\0').map(str::to_owned).collect()
            })
            .collect()
    }
}
