//! Which earlier heads of a PR hand their verdicts to a later one: a merge of the base that leaves the PR's own lines
//! as they were; and which verdicts read the PR's own lines as they are at a commit, whatever base they were
//! given on.

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;
use std::error::Error;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use co_core::{Home, NotASha, PullRequestRef, Refuses, Replace as _, Repo, Sha, Verdict};
use lru::LruCache;
use thiserror::Error;

use crate::github::error::GitHubError;
use crate::github::pull_request::{Base, Compare};
use crate::github::{GitHub, Result};

/// How long a PR's base branch and a head's answer are reused: a PR can be retargeted, and a read that failed is asked
/// again.
pub const FRESH: Duration = Duration::from_secs(60);
/// The compares of commit pairs a `Carry` keeps: they never change, and the watcher asks for the same few each pass.
pub const KEPT_COMPARES: NonZeroUsize = NonZeroUsize::new(256).expect("not zero");

/// Each merge of a base commit already judged, by repository, base branch and merge commit: the earlier head it
/// carries, or None. It holds for good, and stays in this process: the merge gate reads it, so no file any session can
/// write decides it.
static JUDGED: LazyLock<Mutex<HashMap<Judged, Option<Sha>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A merge judged: its repository, base branch and merge commit.
type Judged = (Repo, String, Sha);

/// A lock whose holder may have panicked: what it guards is written whole, or not at all.
trait Entered<T> {
    /// What it guards, once nobody else has it.
    fn enter(&self) -> MutexGuard<'_, T>;
}

impl<T> Entered<T> for Mutex<T> {
    fn enter(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a `Carry` reads the time from, monotonic.
pub type Clock<'a> = Box<dyn Fn() -> Duration + 'a>;
/// The same, for a carry several threads read.
pub type SharedClock = Box<dyn Fn() -> Duration + Send + Sync>;

/// Each commit's parents, one file each under a folder every `co` process shares. A cache: a fact it cannot read or
/// write is asked of GitHub instead, and a wrong entry carries nothing by itself, since every comparison is still read
/// from GitHub.
#[derive(Debug, Clone)]
pub struct Known {
    root: PathBuf,
}

impl Known {
    /// The cache under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The cache every `co` process keeps, `<home>/.cache/co-carry`.
    pub fn home(home: &Home) -> Self {
        Self::new(home.path().join(".cache").join("co-carry"))
    }

    fn path(&self, repo: &Repo, sha: &Sha) -> PathBuf {
        self.root.join("parents").join(repo.as_str()).join(sha.as_str())
    }

    /// The parents kept for `sha`, or None. Any session can write the file, so an entry with a word that is no full
    /// sha is none: only shas reach GitHub's routes. An empty entry is a root commit's.
    pub fn parents(&self, repo: &Repo, sha: &Sha) -> Option<Vec<Sha>> {
        let path = self.path(repo, sha);
        let text = fs::read_to_string(&path).ok()?;
        let parents: std::result::Result<Vec<Sha>, NotASha> = text.split_whitespace().map(str::parse).collect();
        parents
            .inspect_err(|_| {
                tracing::warn!(path = %path.display(), "the carry reads a kept parents entry that is no list of shas as none");
            })
            .ok()
    }

    /// Keeps `parents` for `sha`, whole or not at all: a reader in another process never sees half a file.
    pub fn keep_parents(&self, repo: &Repo, sha: &Sha, parents: &[Sha]) {
        let path = self.path(repo, sha);
        let lines: Vec<&str> = parents.iter().map(Sha::as_str).collect();
        let kept = Self::write(&path, &lines.join("\n"));
        if let Err(e) = kept {
            tracing::warn!(path = %path.display(), error = %e, "the carry keeps no parents");
        }
    }

    fn write(path: &Path, text: &str) -> io::Result<()> {
        let folder = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        path.replace_with(text.as_bytes())
    }
}

/// What a compare changes in one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The lines of its patch read.
    Lines(Vec<String>),
    /// None of its lines, as it was only renamed: the blob it holds at its new path.
    Moved(String),
}

/// One file of a compare: its path, status and old path, with what a comparison reads of its change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineFile {
    /// Its path.
    pub path: String,
    /// GitHub's status.
    pub status: String,
    /// The old path of a rename.
    pub old: Option<String>,
    /// What the compare changes in it.
    pub change: Change,
}

/// A compare's files in order, each with the `+`, `-` and `\` lines of its patch: what it changes, hunk headers aside;
/// with `whole`, every line of its patch, context and hunk headers too: where it changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// The files, in the compare's order.
    pub files: Vec<LineFile>,
}

impl Lines {
    /// A file renamed with no line changed counts by its paths and its blob ([`moved`](crate::FileDiff::moved)). Any
    /// other file GitHub gives no patch for (binary, too large, a mode change) hides what it changes, and so does a
    /// patch GitHub cut short, whose `+` and `-` lines are fewer than its count: both are errors.
    pub fn of(compare: &Compare, whole: bool) -> Result<Self> {
        let first_five = |names: Vec<&str>| names.into_iter().take(5).collect::<Vec<_>>().join(", ");
        let missing: Vec<&str> = compare
            .files
            .iter()
            .filter(|f| f.patch.is_none() && f.moved().is_none())
            .map(|f| f.filename.as_str())
            .collect();
        if !missing.is_empty() {
            return Err(GitHubError::NoPatch {
                files: first_five(missing),
            });
        }
        let changed = |patch: &str| patch.split('\n').filter(|l| l.starts_with(['+', '-'])).count() as u64;
        let cut: Vec<&str> = compare
            .files
            .iter()
            .filter(|f| f.patch.as_deref().is_some_and(|p| changed(p) != f.changes))
            .map(|f| f.filename.as_str())
            .collect();
        if !cut.is_empty() {
            return Err(GitHubError::CutPatch { files: first_five(cut) });
        }
        let files = compare
            .files
            .iter()
            .filter_map(|f| {
                let change = match f.moved() {
                    Some(blob) => Change::Moved(blob.to_owned()),
                    None => Change::Lines(
                        f.patch
                            .as_deref()?
                            .split('\n')
                            .filter(|l| whole || l.starts_with(['+', '-', '\\']))
                            .map(str::to_owned)
                            .collect(),
                    ),
                };
                Some(LineFile {
                    path: f.filename.clone(),
                    status: f.status.clone(),
                    old: f.previous_filename.clone(),
                    change,
                })
            })
            .collect();
        Ok(Self { files })
    }

    /// Each file's path, and its old path where it was renamed.
    pub fn paths(&self) -> BTreeSet<&str> {
        self.files
            .iter()
            .flat_map(|f| std::iter::once(f.path.as_str()).chain(f.old.as_deref()))
            .collect()
    }
}

/// The earlier heads whose verdicts count at a PR's commit, nearest first. Commit B carries commit A when B is a
/// merge whose first parent is A and whose second, M, is a commit of the PR's base branch, and both sides of the merge
/// kept their lines: `M..B` changes what `merge-base(M, A)..A` does, and `A..B` what `merge-base(A, M)..M` does. A
/// chain carries link by link. An answer that shows none of this carries nothing; a read GitHub did not answer is a
/// [`CarryError`].
pub struct Carry<'a> {
    github: &'a dyn GitHub,
    clock: Clock<'a>,
    known: Known,
    /// The PRs the caller goes on to ask about ([`Carry::expect`]).
    expected: Vec<PullRequestRef>,
    read: Arc<Read>,
    /// Whether each answer already read is reused whatever its age ([`Carry::hold`]).
    held: bool,
}

/// Each answer by what was asked, with when it was read.
type Answers<Q, A> = Mutex<HashMap<Q, (Duration, A)>>;

/// What a carry has read of GitHub, by the clock it was read on. Each lock but [`Read::looks`]' and [`Read::bases`]' is
/// held for no read of GitHub.
struct Read {
    /// The look at each PR that is under way, one at a time: the next finds what it read, a failure too.
    looks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Each PR's base branch and that branch's tip, from one read, or why that read did not tell them. Its lock is held
    /// through the read, which is one for all the PRs a caller expects.
    bases: Answers<PullRequestRef, Result<Base, Arc<GitHubError>>>,
    heads: Answers<(String, String), Vec<String>>,
    /// The last failed read of each PR at a commit: until it is asked again, both questions there fail with it.
    failed: Answers<(String, String), CarryError>,
    /// Each compare of two commits, or why GitHub's list of its files is no whole one.
    compares: Mutex<LruCache<(Repo, String, String), Compared>>,
    /// The merged PRs a PR stood on, by the PR, its head and its base's tip: a PR merges only as the tip moves.
    below: Mutex<LruCache<(PullRequestRef, String, String), Vec<Below>>>,
    /// Each commit found in a branch or below a head, by repository and that branch or head: it stays there.
    held: Mutex<LruCache<(Repo, String, Sha), ()>>,
    /// Each commit a branch or a head lacked, by repository and its last commit then: a commit's history never changes.
    lacked: Mutex<LruCache<(Repo, String, Sha), ()>>,
    /// Each answer the log was told of: each look asks again.
    told: Mutex<LruCache<Told, ()>>,
}

/// An answer that shows no carry: who tells of it, the PR's link and the commits asked about.
#[derive(PartialEq, Eq, Hash)]
struct Told {
    teller: &'static str,
    url: String,
    commits: Vec<String>,
}

/// GitHub's answer about two commits, which stays as it is.
type Compared = Result<Arc<Compare>, Arc<GitHubError>>;

/// A merged PR another one stood on.
#[derive(Debug, Clone)]
struct Below {
    /// The head it was merged at.
    head: Sha,
    /// The commit it was merged as.
    landed: Sha,
    /// The base's tip it was merged on.
    onto: Sha,
}

impl Default for Read {
    fn default() -> Read {
        Read {
            looks: Mutex::default(),
            bases: Mutex::default(),
            heads: Mutex::default(),
            failed: Mutex::default(),
            compares: Mutex::new(LruCache::new(KEPT_COMPARES)),
            below: Mutex::new(LruCache::new(KEPT_COMPARES)),
            held: Mutex::new(LruCache::new(KEPT_COMPARES)),
            lacked: Mutex::new(LruCache::new(KEPT_COMPARES)),
            told: Mutex::new(LruCache::new(KEPT_COMPARES)),
        }
    }
}

/// What a long-running process has read of GitHub, lent to each [`Carry`] that asks: one that looks at a PR
/// waits for another's look at the same PR and finds its answers, and for no other look. It is in no file, so no other
/// process writes it.
pub struct KeptCarry {
    github: Arc<dyn GitHub + Send + Sync>,
    known: Known,
    clock: SharedClock,
    read: Arc<Read>,
    /// When the last read ahead began. Its lock is held through that read.
    ahead: Mutex<Option<Duration>>,
}

impl KeptCarry {
    /// Nothing read yet of `github`, with parents kept in `known`, timed by `clock`.
    pub fn new(github: Arc<dyn GitHub + Send + Sync>, known: Known, clock: SharedClock) -> KeptCarry {
        KeptCarry {
            github,
            known,
            clock,
            read: Arc::default(),
            ahead: Mutex::default(),
        }
    }

    /// `ask`'s answer from a carry that knows what the ones before it read.
    pub fn lend<T>(&self, ask: impl FnOnce(&mut Carry<'_>) -> T) -> T {
        ask(&mut Carry {
            github: &*self.github,
            clock: Box::new(|| (self.clock)()),
            known: self.known.clone(),
            expected: Vec::new(),
            read: self.read.clone(),
            held: false,
        })
    }

    /// `read`'s answer, which reads what a pass goes on to ask, once in [`FRESH`] and none in between: whoever comes
    /// while it runs waits for it. The time counts from its start, as each answer ages from its own read, so whoever
    /// skips it finds them fresh.
    pub fn ahead<T>(&self, read: impl FnOnce() -> T) -> Option<T> {
        let mut began = self.ahead.enter();
        let now = (self.clock)();
        let due = began.is_none_or(|at| now.saturating_sub(at) >= FRESH);
        let answer = due.then(|| {
            *began = Some(now);
            read()
        });
        drop(began);
        answer
    }
}

impl<'a> Carry<'a> {
    /// A carry reading `github`, keeping parents in `known`, timed by `clock`.
    pub fn new(github: &'a dyn GitHub, known: Known, clock: Clock<'a>) -> Self {
        Self {
            github,
            clock,
            known,
            expected: Vec::new(),
            read: Arc::default(),
            held: false,
        }
    }

    /// While `held`, reuses each answer already read whatever its age, as a store write does with the answers read
    /// before it took the lock: a wait for the lock longer than [`FRESH`] sends no read to GitHub while every other co
    /// command waits on it. An answer not yet read is still read.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Names the PRs at `urls` as the ones the caller goes on to ask about: the first of them whose base is needed reads
    /// the bases of all in one query, and none is read before one is needed.
    pub fn expect(&mut self, urls: &[&str]) {
        self.expected = urls.iter().filter_map(|url| url.parse().ok()).collect();
    }

    /// Whether an answer read at `at` is reused at `now`.
    fn fresh(&self, at: Duration, now: Duration) -> bool {
        self.kept_at(now)(at)
    }

    /// Of an answer's moment of reading, whether it is reused at `now`: each insert drops the ones that are not.
    fn kept_at(&self, now: Duration) -> impl Fn(Duration) -> bool + use<> {
        let held = self.held;
        move |at| held || now.saturating_sub(at) < FRESH
    }

    /// A monotonic clock from now.
    pub fn monotonic() -> SharedClock {
        let start = Instant::now();
        Box::new(move || start.elapsed())
    }

    /// The earlier heads whose verdicts count at `sha` of the PR at `url`, nearest first; read again after `FRESH`
    /// unless held ([`Carry::hold`]).
    pub fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, CarryError> {
        self.alone(url, |carry| {
            let now = (carry.clock)();
            let key = (url.to_owned(), sha.to_owned());
            if let Some((at, heads)) = carry.read.heads.enter().get(&key)
                && carry.fresh(*at, now)
            {
                return Ok(heads.clone());
            }
            carry.unfailed(url, sha)?;
            let heads = carry.chain(url, sha).map_err(|error| carry.fail(url, sha, error))?;
            let kept = carry.kept_at((carry.clock)());
            let mut read = carry.read.heads.enter();
            read.retain(|_, (at, _)| kept(*at));
            read.insert(key, (now, heads.clone()));
            drop(read);
            Ok(heads)
        })
    }

    /// `look`'s answer about the PR at `url`, once no other look at that PR is under way.
    fn alone<T>(&mut self, url: &str, look: impl FnOnce(&mut Self) -> T) -> T {
        let under_way = {
            let mut looks = self.read.looks.enter();
            looks.retain(|_, look| Arc::strong_count(look) > 1);
            looks.entry(url.to_owned()).or_default().clone()
        };
        let turn = under_way.enter();
        let answer = look(self);
        drop(turn);
        answer
    }

    /// The failure already read for the PR at `url` at `sha`, reused as an answer is.
    fn unfailed(&self, url: &str, sha: &str) -> Result<(), CarryError> {
        match self.read.failed.enter().get(&(url.to_owned(), sha.to_owned())) {
            Some((at, error)) if self.fresh(*at, (self.clock)()) => Err(error.clone()),
            _ => Ok(()),
        }
    }

    /// Keeps `error` as the PR's at `sha`, timed after the read, which may have waited out its deadline.
    fn fail(&mut self, url: &str, sha: &str, error: GitHubError) -> CarryError {
        let error = CarryError {
            url: url.to_owned(),
            sha: sha.to_owned(),
            source: Arc::new(error),
        };
        let at = (self.clock)();
        let kept = self.kept_at(at);
        let mut failed = self.read.failed.enter();
        failed.retain(|_, (at, _)| kept(*at));
        failed.insert((url.to_owned(), sha.to_owned()), (at, error.clone()));
        drop(failed);
        error
    }

    /// Whether `teller` tells the log of the PR at `url` and these `commits` for the first time.
    fn first(&self, teller: &'static str, url: &str, commits: &[&str]) -> bool {
        let told = Told {
            teller,
            url: url.to_owned(),
            commits: commits.iter().copied().map(String::from).collect(),
        };
        self.read.told.enter().put(told, ()).is_none()
    }

    fn chain(&mut self, url: &str, sha: &str) -> Result<Vec<String>> {
        let (Ok(pr), Ok(tip)) = (url.parse::<PullRequestRef>(), sha.parse::<Sha>()) else {
            return Ok(Vec::new());
        };
        let mut heads: Vec<Sha> = Vec::new();
        loop {
            let merge = heads.last().unwrap_or(&tip).clone();
            match self.carried(&pr, &merge) {
                Ok(None) => return Ok(heads.into_iter().map(String::from).collect()),
                // Only forged parents entries name a sha twice, and they carry nothing.
                Ok(Some(earlier)) if earlier == tip || heads.contains(&earlier) => return Ok(Vec::new()),
                Ok(Some(earlier)) => heads.push(earlier),
                Err(error) if error.answered() => {
                    if self.first("chain", url, &[sha]) {
                        tracing::warn!(
                            pr = url,
                            sha,
                            %error,
                            "co_github::Carry::chain: GitHub's answer shows no merge, so no earlier head's verdict counts at \
                             this commit"
                        );
                    }
                    return Ok(Vec::new());
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Whether the PR's base branch holds the base tip `verdict` was given on; no for one with no recorded base tip. The
    /// failure of a read is kept with the commit the verdict was given at.
    pub fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        let (Ok(pr), Some(read_on)) = (url.parse::<PullRequestRef>(), read_on(verdict)) else {
            return Ok(false);
        };
        self.shown(url, verdict, &[read_on.as_str()], |carry| {
            let base = carry.base(&pr)?;
            carry.holds(&pr.repo, &base.branch, &base.tip, &read_on)
        })
    }

    /// Whether the base tip `after` was given on holds the one `before` was given on; no where either names none. The
    /// failure of a read is kept with the commit `after` was given at.
    pub fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, CarryError> {
        let (Ok(pr), Some(old), Some(new)) = (url.parse::<PullRequestRef>(), read_on(before), read_on(after)) else {
            return Ok(false);
        };
        self.shown(url, after, &[old.as_str(), new.as_str()], |carry| {
            carry.holds(&pr.repo, new.as_str(), new.as_str(), &old)
        })
    }

    /// `held` of the base `verdict` was given on, which looks at `bases`; no where GitHub's answer does not show it.
    fn shown(
        &mut self,
        url: &str,
        verdict: &Verdict,
        bases: &[&str],
        held: impl FnOnce(&mut Self) -> Result<bool>,
    ) -> Result<bool, CarryError> {
        let given = verdict.sha.as_deref().unwrap_or_default();
        self.alone(url, |carry| {
            carry.unfailed(url, given)?;
            match held(carry) {
                Ok(held) => Ok(held),
                Err(error) if error.answered() => {
                    if carry.first("shown", url, &[&[given], bases].concat()) {
                        tracing::warn!(
                            pr = url,
                            given,
                            %error,
                            "co_github::Carry::shown: GitHub does not show that the base holds the one a verdict was \
                             given on, so the verdict does not count"
                        );
                    }
                    Ok(false)
                }
                Err(error) => Err(carry.fail(url, given, error)),
            }
        })
    }

    /// Whether `line`, a branch or a head whose last commit is `tip`, holds `sha`.
    fn holds(&mut self, repo: &Repo, line: &str, tip: &str, sha: &Sha) -> Result<bool> {
        let key = (repo.clone(), line.to_owned(), sha.clone());
        if sha.as_str() == tip || self.read.held.enter().get(&key).is_some() {
            return Ok(true);
        }
        let lacked = (repo.clone(), tip.to_owned(), sha.clone());
        if self.read.lacked.enter().get(&lacked).is_some() {
            return Ok(false);
        }
        let held = self.github.contains(repo, sha, tip)?;
        if held {
            self.read.held.enter().put(key, ());
        } else {
            self.read.lacked.enter().put(lacked, ());
        }
        Ok(held)
    }

    /// The head `merge` carries on `pr`, or None.
    fn carried(&mut self, pr: &PullRequestRef, merge: &Sha) -> Result<Option<Sha>> {
        let repo = &pr.repo;
        let parents = self.parents(repo, merge)?;
        let [head, merged] = parents.as_slice() else {
            return Ok(None);
        };
        let base = self.base(pr)?.branch;
        let key = (repo.to_owned(), base.clone(), merge.clone());
        if let Some(judged) = JUDGED.enter().get(&key) {
            return Ok(judged.clone());
        }
        if !self.github.contains(repo, merged, &format!("refs/heads/{base}"))? {
            return Ok(None);
        }
        let kept = self.lines(repo, merged.as_str(), merge.as_str(), false)?
            == self.lines(repo, merged.as_str(), head.as_str(), false)?
            && self.lines(repo, head.as_str(), merge.as_str(), false)?
                == self.lines(repo, head.as_str(), merged.as_str(), false)?;
        let judged = kept.then(|| head.clone());
        JUDGED.enter().insert(key, judged.clone());
        Ok(judged)
    }

    /// Whether a verdict given at another commit read the PR's own lines as they are at `sha`, against the tip its base
    /// branch has now: against the base it was given on (`same`), or against a PR below that has merged since
    /// (`landed`). A verdict with no recorded base tip, or an answer without those lines, is no.
    pub fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        let Some(given) = verdict.sha.as_deref().filter(|given| !given.is_empty()) else {
            return Ok(false);
        };
        let Ok(pr) = url.parse::<PullRequestRef>() else {
            return Ok(false);
        };
        let Some(base_sha) = verdict.base_sha.as_deref() else {
            return Ok(false);
        };
        self.alone(url, |carry| {
            carry.unfailed(url, sha)?;
            let kept = carry.base(&pr).and_then(|base| {
                Ok(carry.same(&pr.repo, &base.tip, sha, verdict)? || carry.landed(&pr, &base, sha, verdict)?)
            });
            match kept {
                Ok(same) => Ok(same),
                Err(error) if error.answered() => {
                    if carry.first("kept", url, &[sha, given, base_sha]) {
                        tracing::warn!(
                            pr = url,
                            sha,
                            given,
                            %error,
                            "co_github::Carry::kept: GitHub's answer does not show the PR's lines, so the verdict given at \
                             another commit does not count at this one"
                        );
                    }
                    Ok(false)
                }
                Err(error) => Err(carry.fail(url, sha, error)),
            }
        })
    }

    /// Whether the PR's patch from base tip `tip` to `head` is the one from the base tip the verdict recorded to the
    /// commit it was given at, every line and hunk header alike: what its reviewer read, in the same place, whatever
    /// base or commits lie between. Where the base moved between the two tips, no PR file may be one it changed: there
    /// a line's place is no longer comparable. No for a verdict with no recorded base tip.
    pub fn same(&mut self, repo: &Repo, tip: &str, head: &str, verdict: &Verdict) -> Result<bool> {
        let (Some(given), Some(base)) = (verdict.sha.as_deref(), verdict.base_sha.as_deref()) else {
            return Ok(false);
        };
        let now = self.lines(repo, tip, head, true)?;
        if now != self.lines(repo, base, given, true)? {
            return Ok(false);
        }
        if base == tip {
            return Ok(true);
        }
        let moved = self.compare(repo, base, tip)?;
        Ok(moved.paths().is_disjoint(&now.paths()))
    }

    /// Whether the PR stood on another at the commit the verdict was given at, that one has merged since, and the PR's
    /// patch against the base's tip is now the one it had on top of the other's head, as [`Carry::same`] compares two.
    /// While the other is open nothing is kept, since its lines would reach the base through this PR unread; nor where
    /// the base or `head` lacks what it merged as, since the patch then holds its lines too.
    /// The verdict was given on the base branch or on the other PR. Where two merged ones fit, nothing says which it
    /// stood on, so nothing is kept either.
    fn landed(&mut self, pr: &PullRequestRef, base: &Base, head: &str, verdict: &Verdict) -> Result<bool> {
        let (Some(given), Some(read_on)) = (verdict.sha.as_deref(), read_on(verdict)) else {
            return Ok(false);
        };
        let repo = &pr.repo;
        let mut fits = 0;
        for below in self.below(pr, base, head)? {
            let now = self.lines(repo, &base.tip, head, true)?;
            if now != self.lines(repo, below.head.as_str(), given, true)? {
                continue;
            }
            let other = below.head.as_str();
            if !self.holds(repo, other, other, &read_on)? && !self.holds(repo, &base.branch, &base.tip, &read_on)? {
                continue;
            }
            // It merged as it was read, with nothing edited on the way in.
            let (onto, merged) = (below.onto.as_str(), below.landed.as_str());
            if self.lines(repo, onto, merged, false)? != self.lines(repo, onto, below.head.as_str(), false)? {
                continue;
            }
            // What else moved since the verdict: the PR below, the base before it merged, and the base after.
            let moves = [
                (given, below.head.as_str()),
                (below.head.as_str(), onto),
                (merged, base.tip.as_str()),
            ];
            let mut apart = true;
            for (from, to) in moves {
                apart &= self.compare(repo, from, to)?.paths().is_disjoint(&now.paths());
            }
            fits += usize::from(apart);
        }
        Ok(fits == 1)
    }

    /// The other PRs merged into `base` that commits of `pr` belong to: a PR holds the commits of one it stood on.
    fn below(&mut self, pr: &PullRequestRef, base: &Base, head: &str) -> Result<Vec<Below>> {
        let key = (pr.clone(), head.to_owned(), base.tip.clone());
        if let Some(kept) = self.read.below.enter().get(&key) {
            return Ok(kept.clone());
        }
        let mut below = Vec::new();
        for other in self.github.merged_below(pr)? {
            if other.base != base.branch {
                continue;
            }
            if let Some(onto) = self.parents(&pr.repo, &other.landed)?.into_iter().next() {
                below.push(Below {
                    head: other.head,
                    landed: other.landed,
                    onto,
                });
            }
        }
        self.read.below.enter().put(key, below.clone());
        Ok(below)
    }

    /// The parents of `sha`, kept for every process once read.
    fn parents(&self, repo: &Repo, sha: &Sha) -> Result<Vec<Sha>> {
        if let Some(parents) = self.known.parents(repo, sha) {
            return Ok(parents);
        }
        let parents = self.github.parents(repo, sha)?;
        self.known.keep_parents(repo, sha, &parents);
        Ok(parents)
    }

    /// The PR's base branch and its tip, read once per `FRESH` unless held, so every comparison of a pass uses one tip.
    /// The read takes the bases of the expected PRs along, and one that fails or leaves a PR out is kept as an answer is,
    /// so a pass asks a GitHub that refuses once and not for each PR.
    fn base(&mut self, pr: &PullRequestRef) -> Result<Base> {
        let read = self.read.clone();
        let mut bases = read.bases.enter();
        let now = (self.clock)();
        let kept = |pr: &PullRequestRef| bases.get(pr).filter(|(at, _)| self.fresh(*at, now));
        if let Some((_, base)) = kept(pr) {
            return base.clone().map_err(GitHubError::Kept);
        }
        let due = self.expected.iter().filter(|pr| kept(pr).is_none());
        let asked: BTreeSet<&PullRequestRef> = due.chain([pr]).collect();
        let asked: Vec<PullRequestRef> = asked.into_iter().cloned().collect();
        let answer = self.github.bases(&asked).map_err(Arc::new);
        let at = (self.clock)();
        let told = |pr: &PullRequestRef| match &answer {
            // GitHub also names none to a login that does not see the repository, and in a part of an answer.
            Ok(named) => named.get(pr).cloned().ok_or_else(|| {
                Arc::new(GitHubError::Failed {
                    command: "gh api graphql".to_owned(),
                    stderr: format!("GitHub names no base of {pr}"),
                })
            }),
            Err(error) => Err(error.clone()),
        };
        let kept = self.kept_at(at);
        bases.retain(|_, (at, _)| kept(*at));
        bases.extend(asked.iter().map(|asked| (asked.clone(), (at, told(asked)))));
        drop(bases);
        told(pr).map_err(GitHubError::Kept)
    }

    fn lines(&mut self, repo: &Repo, base: &str, head: &str, whole: bool) -> Result<Lines> {
        let compare = self.compare(repo, base, head)?;
        Lines::of(&compare, whole)
    }

    /// A compare between two commits never changes, so it is kept, and so is the answer that its list of files is cut
    /// short; one naming a branch is read each time.
    fn compare(&mut self, repo: &Repo, base: &str, head: &str) -> Result<Arc<Compare>> {
        if base.parse::<Sha>().is_err() || head.parse::<Sha>().is_err() {
            return self.github.compare(repo, base, head).map(Arc::new);
        }
        let key = (repo.to_owned(), base.to_owned(), head.to_owned());
        if let Some(kept) = self.read.compares.enter().get(&key) {
            return kept.clone().map_err(GitHubError::Kept);
        }
        let compared = match self.github.compare(repo, base, head) {
            Ok(compare) => Ok(Arc::new(compare)),
            Err(cut @ GitHubError::Capped { .. }) => Err(Arc::new(cut)),
            Err(error) => return Err(error),
        };
        self.read.compares.enter().put(key, compared.clone());
        compared.map_err(GitHubError::Kept)
    }
}

/// The base tip `verdict` was given on, where it recorded one.
fn read_on(verdict: &Verdict) -> Option<Sha> {
    verdict.base_sha.as_deref()?.parse().ok()
}

/// GitHub did not answer a read that tells which earlier verdicts count at a PR's commit.
#[derive(Clone, Debug, Error)]
#[error("GitHub did not tell which earlier verdicts count on {url} at {sha}: {source}")]
pub struct CarryError {
    /// The PR's link.
    pub url: String,
    /// The commit asked about.
    pub sha: String,
    /// The read that failed.
    pub source: Arc<GitHubError>,
}

impl Refuses for CarryError {}

/// What tells a task's ballot which earlier heads' verdicts count at a PR's commit.
pub trait Carries {
    /// Why an answer was not read; [`Infallible`] for a carry that reads nothing.
    type Error: Error;

    /// The earlier heads whose verdicts count at `sha` of the PR at `url`, nearest first.
    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, Self::Error>;
    /// Whether `verdict`, given at another commit, still counts at `sha` of the PR at `url`.
    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, Self::Error>;
    /// Whether the base `verdict` was given on is in the base branch the PR at `url` has now. An approve given on
    /// another branch counts at no commit by its head alone.
    fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, Self::Error>;
    /// Whether the base `after` was given on holds the one `before` was given on.
    fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, Self::Error>;
    /// While `held`, reuses each answer already read whatever its age, so a store write asks GitHub nothing its read
    /// before the lock already answered.
    fn hold(&mut self, held: bool);
    /// Names the PRs at `urls` as the ones asked about next, so that one query can answer for all.
    fn expect(&mut self, urls: &[&str]);
}

impl Carries for Carry<'_> {
    type Error = CarryError;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, CarryError> {
        Carry::heads(self, url, sha)
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        Carry::kept(self, url, sha, verdict)
    }

    fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        Carry::on_base(self, url, verdict)
    }

    fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, CarryError> {
        Carry::reads_on(self, url, before, after)
    }

    fn hold(&mut self, held: bool) {
        Carry::hold(self, held);
    }

    fn expect(&mut self, urls: &[&str]) {
        Carry::expect(self, urls);
    }
}

/// A carry that carries nothing: each verdict counts only at the commit it was given at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoCarry;

impl Carries for NoCarry {
    type Error = Infallible;

    fn heads(&mut self, _url: &str, _sha: &str) -> Result<Vec<String>, Infallible> {
        Ok(Vec::new())
    }

    fn kept(&mut self, _url: &str, _sha: &str, _verdict: &Verdict) -> Result<bool, Infallible> {
        Ok(false)
    }

    /// It knows no base, so a verdict counts at its own commit whatever it was given on.
    fn on_base(&mut self, _url: &str, _verdict: &Verdict) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(&mut self, _url: &str, _before: &Verdict, _after: &Verdict) -> Result<bool, Infallible> {
        Ok(true)
    }

    /// It keeps no answer to hold.
    fn hold(&mut self, _held: bool) {}

    /// It asks GitHub nothing.
    fn expect(&mut self, _urls: &[&str]) {}
}

impl<C: Carries + ?Sized> Carries for Box<C> {
    type Error = C::Error;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, C::Error> {
        (**self).heads(url, sha)
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        (**self).kept(url, sha, verdict)
    }

    fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        (**self).on_base(url, verdict)
    }

    fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, C::Error> {
        (**self).reads_on(url, before, after)
    }

    fn hold(&mut self, held: bool) {
        (**self).hold(held);
    }

    fn expect(&mut self, urls: &[&str]) {
        (**self).expect(urls);
    }
}

/// A carry where there is one; none carries nothing, as [`NoCarry`] does.
impl<C: Carries> Carries for Option<C> {
    type Error = C::Error;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, C::Error> {
        self.as_mut().map_or(Ok(Vec::new()), |carry| carry.heads(url, sha))
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        self.as_mut().map_or(Ok(false), |carry| carry.kept(url, sha, verdict))
    }

    fn on_base(&mut self, url: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        self.as_mut().map_or(Ok(true), |carry| carry.on_base(url, verdict))
    }

    fn reads_on(&mut self, url: &str, before: &Verdict, after: &Verdict) -> Result<bool, C::Error> {
        self.as_mut()
            .map_or(Ok(true), |carry| carry.reads_on(url, before, after))
    }

    fn hold(&mut self, held: bool) {
        if let Some(carry) = self {
            carry.hold(held);
        }
    }

    fn expect(&mut self, urls: &[&str]) {
        if let Some(carry) = self {
            carry.expect(urls);
        }
    }
}
