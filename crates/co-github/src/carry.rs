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
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use co_core::{Home, PullRequestRef, Refusal, Replace as _, Repo, Verdict};
use lru::LruCache;
use thiserror::Error;

use crate::github::error::GitHubError;
use crate::github::gh::is_full_sha;
use crate::github::pull_request::Compare;
use crate::github::{GitHub, Result};

/// How long a PR's base branch and a head's answer are reused: a PR can be retargeted, and a read that failed is asked
/// again.
pub const FRESH: Duration = Duration::from_secs(60);
/// The compares of commit pairs a `Carry` keeps: they never change, and the watcher asks for the same few each pass.
pub const KEPT_COMPARES: NonZeroUsize = NonZeroUsize::new(256).expect("not zero");

/// Each merge of a base commit already judged, by repository, base branch and merge commit: the earlier head it
/// carries, or None. It holds for good, and stays in this process: the merge gate reads it, so no file any session can
/// write decides it.
static JUDGED: LazyLock<Mutex<HashMap<Judged, Option<String>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// A merge judged: its repository, base branch and merge commit.
type Judged = (String, String, String);

/// What a `Carry` reads the time from, monotonic.
pub type Clock<'a> = Box<dyn Fn() -> Duration + 'a>;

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

    /// None unless `repo` is `owner/name` and `sha` a full sha, so neither can name a path outside the cache.
    fn path(&self, repo: &str, sha: &str) -> Option<PathBuf> {
        let named = repo.parse::<Repo>().is_ok();
        (named && is_full_sha(sha)).then(|| self.root.join("parents").join(repo).join(sha))
    }

    /// The parents kept for `sha`, or None. Any session can write the file, so an entry with a word that is no full
    /// sha is none: only shas reach GitHub's routes. An empty entry is a root commit's.
    pub fn parents(&self, repo: &str, sha: &str) -> Option<Vec<String>> {
        let path = self.path(repo, sha)?;
        let text = fs::read_to_string(&path).ok()?;
        let parents: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        let shas = parents.iter().all(|p| is_full_sha(p));
        if !shas {
            tracing::warn!(path = %path.display(), "the carry reads a kept parents entry that is no list of shas as none");
        }
        shas.then_some(parents)
    }

    /// Keeps `parents` for `sha`, whole or not at all: a reader in another process never sees half a file.
    pub fn keep_parents(&self, repo: &str, sha: &str, parents: &[String]) {
        let Some(path) = self.path(repo, sha) else {
            tracing::warn!(repo, sha, "the carry keeps no parents for a malformed repo or sha");
            return;
        };
        if !parents.iter().all(|p| is_full_sha(p)) {
            tracing::warn!(path = %path.display(), "the carry keeps no parents that are no shas");
            return;
        }
        let kept = Self::write(&path, &parents.join("\n"));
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

/// One file of a compare: its path, status and old path, with the lines of its patch a comparison reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineFile {
    /// Its path.
    pub path: String,
    /// GitHub's status.
    pub status: String,
    /// The old path of a rename.
    pub old: Option<String>,
    /// The lines of its patch read.
    pub lines: Vec<String>,
}

/// A compare's files in order, each with the `+`, `-` and `\` lines of its patch: what it changes, hunk headers aside;
/// with `whole`, every line of its patch, context and hunk headers too: where it changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lines {
    /// The files, in the compare's order.
    pub files: Vec<LineFile>,
}

impl Lines {
    /// A file GitHub gives no patch for (binary, too large, a mode change or a rename with no edit) hides what it
    /// changes, and so does a patch GitHub cut short, whose `+` and `-` lines are fewer than its count: both are
    /// errors.
    pub fn of(compare: &Compare, whole: bool) -> Result<Self> {
        let first_five = |names: Vec<&str>| names.into_iter().take(5).collect::<Vec<_>>().join(", ");
        let missing: Vec<&str> = compare
            .files
            .iter()
            .filter(|f| f.patch.is_none())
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
                let lines = f
                    .patch
                    .as_deref()?
                    .split('\n')
                    .filter(|l| whole || l.starts_with(['+', '-', '\\']));
                Some(LineFile {
                    path: f.filename.clone(),
                    status: f.status.clone(),
                    old: f.previous_filename.clone(),
                    lines: lines.map(str::to_owned).collect(),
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
    /// Each PR's base branch and that branch's tip, from one read.
    bases: HashMap<String, (Duration, (String, String))>,
    heads: HashMap<(String, String), (Duration, Vec<String>)>,
    /// The last failed read of each PR at a commit: until it is asked again, both questions there fail with it.
    failed: HashMap<(String, String), (Duration, CarryError)>,
    compares: LruCache<(String, String, String), Compare>,
    /// Whether each answer already read is reused whatever its age ([`Carry::hold`]).
    held: bool,
}

impl<'a> Carry<'a> {
    /// A carry reading `github`, keeping parents in `known`, timed by `clock`.
    pub fn new(github: &'a dyn GitHub, known: Known, clock: Clock<'a>) -> Self {
        Self {
            github,
            clock,
            known,
            bases: HashMap::new(),
            heads: HashMap::new(),
            failed: HashMap::new(),
            compares: LruCache::new(KEPT_COMPARES),
            held: false,
        }
    }

    /// While `held`, reuses each answer already read whatever its age, as a store write does with the answers read
    /// before it took the lock: a wait for the lock longer than [`FRESH`] sends no read to GitHub while every other co
    /// command waits on it. An answer not yet read is still read.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Whether an answer read at `at` is reused at `now`.
    fn fresh(&self, at: Duration, now: Duration) -> bool {
        self.held || now.saturating_sub(at) < FRESH
    }

    /// A monotonic clock from now.
    pub fn monotonic() -> Clock<'static> {
        let start = Instant::now();
        Box::new(move || start.elapsed())
    }

    /// The earlier heads whose verdicts count at `sha` of the PR at `url`, nearest first; read again after `FRESH`
    /// unless held ([`Carry::hold`]).
    pub fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, CarryError> {
        let now = (self.clock)();
        let key = (url.to_owned(), sha.to_owned());
        if let Some((at, heads)) = self.heads.get(&key)
            && self.fresh(*at, now)
        {
            return Ok(heads.clone());
        }
        self.unfailed(url, sha)?;
        let heads = self.chain(url, sha).map_err(|error| self.fail(url, sha, error))?;
        self.heads.insert(key, (now, heads.clone()));
        Ok(heads)
    }

    /// The failure already read for the PR at `url` at `sha`, reused as an answer is.
    fn unfailed(&self, url: &str, sha: &str) -> Result<(), CarryError> {
        match self.failed.get(&(url.to_owned(), sha.to_owned())) {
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
        self.failed
            .insert((url.to_owned(), sha.to_owned()), (at, error.clone()));
        error
    }

    fn chain(&mut self, url: &str, sha: &str) -> Result<Vec<String>> {
        let Ok(pr) = url.parse::<PullRequestRef>() else {
            return Ok(Vec::new());
        };
        let mut heads: Vec<String> = Vec::new();
        loop {
            let merge = heads.last().map_or(sha, String::as_str).to_owned();
            match self.carried(url, pr.repo.as_str(), &merge) {
                Ok(None) => return Ok(heads),
                // Only forged parents entries name a sha twice, and they carry nothing.
                Ok(Some(earlier)) if earlier == sha || heads.contains(&earlier) => return Ok(Vec::new()),
                Ok(Some(earlier)) => heads.push(earlier),
                Err(error) if error.answered() => {
                    tracing::warn!(
                        pr = url,
                        sha,
                        %error,
                        "co_github::Carry::chain: GitHub's answer shows no merge, so no earlier head's verdict counts at \
                         this commit"
                    );
                    return Ok(Vec::new());
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The head `merge` carries, or None.
    fn carried(&mut self, url: &str, repo: &str, merge: &str) -> Result<Option<String>> {
        let parents = match self.known.parents(repo, merge) {
            Some(parents) => parents,
            None => {
                let parents = self.github.parents(repo, merge)?;
                // A garbled answer is a failed read: no word of it reaches a route or the cache.
                if !parents.iter().all(|p| is_full_sha(p)) {
                    tracing::warn!(
                        repo,
                        merge,
                        "GitHub answers parents that are no shas; the carry carries nothing"
                    );
                    return Err(GitHubError::Shape {
                        what: format!("the parents of {merge}"),
                        answer: parents.join(" ").chars().take(80).collect(),
                    });
                }
                self.known.keep_parents(repo, merge, &parents);
                parents
            }
        };
        let [head, merged] = parents.as_slice() else {
            return Ok(None);
        };
        let (base, _) = self.base(url)?;
        let key = (repo.to_owned(), base.clone(), merge.to_owned());
        if let Some(judged) = JUDGED.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
            return Ok(judged.clone());
        }
        if !self.github.contains(repo, merged, &format!("refs/heads/{base}"))? {
            return Ok(None);
        }
        let kept = self.lines(repo, merged, merge, false)? == self.lines(repo, merged, head, false)?
            && self.lines(repo, head, merge, false)? == self.lines(repo, head, merged, false)?;
        let judged = kept.then(|| head.clone());
        JUDGED
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key, judged.clone());
        Ok(judged)
    }

    /// Whether a verdict given at another commit read the PR's own lines as they are at `sha` (`same`), against the
    /// tip its base branch has now. A verdict with no recorded base tip, or an answer without those lines, is no.
    pub fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        if verdict.base_sha.is_none() || verdict.sha.as_deref().is_none_or(str::is_empty) {
            return Ok(false);
        }
        let Ok(pr) = url.parse::<PullRequestRef>() else {
            return Ok(false);
        };
        self.unfailed(url, sha)?;
        match self
            .base(url)
            .and_then(|(_, tip)| self.same(pr.repo.as_str(), &tip, sha, verdict))
        {
            Ok(same) => Ok(same),
            Err(error) if error.answered() => {
                tracing::warn!(
                    pr = url,
                    sha,
                    given = verdict.sha.as_deref(),
                    %error,
                    "co_github::Carry::kept: GitHub's answer does not show the PR's lines, so the verdict given at \
                     another commit does not count at this one"
                );
                Ok(false)
            }
            Err(error) => Err(self.fail(url, sha, error)),
        }
    }

    /// Whether the PR's patch from base tip `tip` to `head` is the one from the base tip the verdict recorded to the
    /// commit it was given at, every line and hunk header alike: what its reviewer read, in the same place, whatever
    /// base or commits lie between. Where the base moved between the two tips, no PR file may be one it changed: there
    /// a line's place is no longer comparable. No for a verdict with no recorded base tip.
    pub fn same(&mut self, repo: &str, tip: &str, head: &str, verdict: &Verdict) -> Result<bool> {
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

    /// The PR's base branch and its tip, read once per `FRESH` unless held, so every comparison of a pass uses one tip.
    fn base(&mut self, url: &str) -> Result<(String, String)> {
        let now = (self.clock)();
        if let Some((at, base)) = self.bases.get(url)
            && self.fresh(*at, now)
        {
            return Ok(base.clone());
        }
        let pr = self.github.pull_request(Some(url), None, Path::new("."))?;
        let tip = if pr.base_sha.is_empty() {
            format!("refs/heads/{}", pr.base)
        } else {
            pr.base_sha
        };
        let base = (pr.base, tip);
        self.bases.insert(url.to_owned(), ((self.clock)(), base.clone()));
        Ok(base)
    }

    fn lines(&mut self, repo: &str, base: &str, head: &str, whole: bool) -> Result<Lines> {
        Lines::of(&self.compare(repo, base, head)?, whole)
    }

    /// A compare between two commits never changes, so it is kept; one naming a branch is read each time.
    fn compare(&mut self, repo: &str, base: &str, head: &str) -> Result<Compare> {
        if !(is_full_sha(base) && is_full_sha(head)) {
            return self.github.compare(repo, base, head);
        }
        let key = (repo.to_owned(), base.to_owned(), head.to_owned());
        if let Some(kept) = self.compares.get(&key) {
            return Ok(kept.clone());
        }
        let compare = self.github.compare(repo, base, head)?;
        self.compares.put(key, compare.clone());
        Ok(compare)
    }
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

impl From<CarryError> for Refusal {
    fn from(error: CarryError) -> Refusal {
        Refusal::new(error.to_string())
    }
}

/// What tells a task's ballot which earlier heads' verdicts count at a PR's commit.
pub trait Carries {
    /// Why an answer was not read; [`Infallible`] for a carry that reads nothing.
    type Error: Error;

    /// The earlier heads whose verdicts count at `sha` of the PR at `url`, nearest first.
    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, Self::Error>;
    /// Whether `verdict`, given at another commit, still counts at `sha` of the PR at `url`.
    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, Self::Error>;
    /// While `held`, reuses each answer already read whatever its age, so a store write asks GitHub nothing its read
    /// before the lock already answered.
    fn hold(&mut self, held: bool);
}

impl Carries for Carry<'_> {
    type Error = CarryError;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, CarryError> {
        Carry::heads(self, url, sha)
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, CarryError> {
        Carry::kept(self, url, sha, verdict)
    }

    fn hold(&mut self, held: bool) {
        Carry::hold(self, held);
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

    /// It keeps no answer to hold.
    fn hold(&mut self, _held: bool) {}
}

impl<C: Carries + ?Sized> Carries for Box<C> {
    type Error = C::Error;

    fn heads(&mut self, url: &str, sha: &str) -> Result<Vec<String>, C::Error> {
        (**self).heads(url, sha)
    }

    fn kept(&mut self, url: &str, sha: &str, verdict: &Verdict) -> Result<bool, C::Error> {
        (**self).kept(url, sha, verdict)
    }

    fn hold(&mut self, held: bool) {
        (**self).hold(held);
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

    fn hold(&mut self, held: bool) {
        if let Some(carry) = self {
            carry.hold(held);
        }
    }
}
