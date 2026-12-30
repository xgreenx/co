//! Which earlier heads of a PR hand their verdicts to a later one: a merge of the base that leaves the PR's own lines
//! as they were; and which verdicts read the PR's own lines as they are at a commit, whatever base they were
//! given on.

use std::{
    collections::{
        BTreeSet,
        HashMap,
        hash_map::Entry,
    },
    convert::Infallible,
    error::Error,
    fs,
    hash::Hash,
    io,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        MutexGuard,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Live,
    NotASha,
    PullRequestRef,
    Refuses,
    Replace as _,
    Repo,
    ScopedAnswer,
    Sha,
    Verdict,
    Whole as _,
};
use lru::LruCache;
use thiserror::Error;

mod announced;
mod carried;
mod copies;
mod edits;
mod lent;
mod second_look;
mod told;

use announced::Announced;
pub use announced::{
    Hook,
    Hooks,
    News,
    STANDS,
};
pub use carried::{
    AsTold,
    Carried,
    Recorder,
    Untold,
};
pub use copies::{
    Copies,
    TellsCompares,
};
pub use edits::Step;
pub use lent::{
    CarryAnswer,
    CarryAsk,
    CarryQuestion,
    CarryRoute,
    Lent,
};
pub use second_look::{
    AlwaysReadBy,
    ReadBy,
    SecondLook,
};

use crate::github::{
    GitHub,
    Result,
    answers::Answers,
    beside::Beside as _,
    error::GitHubError,
    pull_request::{
        Base,
        Compare,
        Tips,
    },
};

/// How long a PR's base branch and a head's answer are reused where no event tells of a change, and how long a read that
/// failed is.
pub const FRESH: Duration = Duration::from_secs(60);
/// The compares of commit pairs a [`Known`] keeps: they never change, and each pass asks for the same few.
pub const KEPT_COMPARES: NonZeroUsize = NonZeroUsize::new(256).expect("not zero");
/// How many bytes of patches those hold at most: past it the ones asked for longest ago go, and are read from the copy's
/// folder when asked for again.
pub const KEPT_PATCHES: usize = 16 << 20;

/// Each merge of a base commit already judged, by repository, base branch and merge commit: the earlier head it
/// carries, or None. It holds for good, and stays in this process: the merge gate reads it. What it rests on comes from
/// GitHub and from the copies of the repositories with the comparisons kept in them ([`Copies`]), which are trusted.
///
/// What a look judged by the copies counts for no merge.
static JUDGED: LazyLock<Mutex<HashMap<Judged, Option<Sha>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A merge judged: its repository, base branch and merge commit, and whether GitHub told that the branch holds it.
type Judged = (Repo, String, Sha, bool);

/// A lock whose holder may have panicked: what it guards is written whole, or not at all.
trait Entered<T> {
    /// What it guards, once nobody else has it.
    fn enter(&self) -> MutexGuard<'_, T>;
}

impl<T> Entered<T> for Mutex<T> {
    fn enter(&self) -> MutexGuard<'_, T> {
        self.lock().whole()
    }
}

/// What a `Carry` reads the time from, monotonic.
pub type Clock<'a> = Box<dyn Fn() -> Duration + 'a>;
/// The same, for a carry several threads read.
pub type SharedClock = Box<dyn Fn() -> Duration + Send + Sync>;

/// Each commit's parents, one file each under a folder that the daemon alone writes. A cache: a fact it cannot read or
/// write is asked of GitHub instead, and a wrong entry of parents carries nothing by itself, since every comparison is still
/// made: by GitHub, or by the copies, which are trusted.
/// Its clones share the compares this process read.
#[derive(Debug, Clone)]
pub struct Known {
    root: PathBuf,
    /// Each compare of two commits by the GitHub at hand, or why its list of the files is no whole one.
    compares: Arc<Mutex<Compares>>,
    /// Who makes them in its place, and keeps them.
    by: Option<Arc<dyn TellsCompares>>,
    /// Whether the GitHub at hand is asked which commit holds which, whoever makes the compares.
    merges: bool,
}

impl Known {
    /// The cache under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            compares: Arc::new(Mutex::new(Compares::default())),
            by: None,
            merges: false,
        }
    }

    /// The same for who merges: whether a branch holds a commit is asked of GitHub, which merges into it.
    pub fn for_merges(self) -> Self {
        Self {
            merges: true,
            ..self
        }
    }

    /// Whether the history of `newer` holds `older`.
    fn holds(
        &self,
        github: &dyn GitHub,
        repo: &Repo,
        newer: &Sha,
        older: &Sha,
    ) -> Result<bool> {
        match self.copies() {
            Some(by) => by.holds(repo, newer, older),
            None => github.contains(repo, older, newer.as_str()),
        }
    }

    /// Who tells which commit holds which in place of the GitHub at hand; none for who merges.
    fn copies(&self) -> Option<&dyn TellsCompares> {
        self.by.as_deref().filter(|_| !self.merges)
    }

    /// The same, whose commits `by` compares.
    pub fn compared_by(self, by: Arc<dyn TellsCompares>) -> Self {
        Self {
            by: Some(by),
            ..self
        }
    }

    fn path(&self, repo: &Repo, sha: &Sha) -> PathBuf {
        self.root
            .join("parents")
            .join(repo.as_str())
            .join(sha.as_str())
    }

    /// The parents kept for `sha`, or None. An entry with a word that is no full sha is none: only shas reach GitHub's
    /// routes. An empty entry is a root commit's.
    pub fn parents(&self, repo: &Repo, sha: &Sha) -> Option<Vec<Sha>> {
        let path = self.path(repo, sha);
        let text = fs::read_to_string(&path).ok()?;
        let parents: std::result::Result<Vec<Sha>, NotASha> =
            text.split_whitespace().map(str::parse).collect();
        parents
            .inspect_err(|_| {
                tracing::warn!(path = %path.display(), "the carry reads a kept parents entry that is no list of shas as none");
            })
            .ok()
    }

    /// The compare of `pair`, a base and a head: one between two commits never changes, so GitHub's is kept, and so is its
    /// answer that the list of files is cut short.
    fn compare(
        &self,
        github: &dyn GitHub,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
    ) -> Result<Compared> {
        if let Some(by) = &self.by {
            return by.compare(repo, (base, head)).map(Ok);
        }
        let key = (repo.clone(), base.clone(), head.clone());
        if let Some(kept) = self.compares.enter().get(&key) {
            return Ok(kept);
        }
        let compared = match github.compare(repo, base.as_str(), head.as_str()) {
            Ok(compare) => Ok(Arc::new(compare)),
            Err(cut @ GitHubError::Capped { .. }) => Err(Arc::new(cut)),
            Err(error) => return Err(error),
        };
        self.compares.enter().put(key, compared.clone());
        Ok(compared)
    }

    /// Whether the two compares of `pairs`, each from a base to a head, hold the same lines. `github` is asked for both
    /// at once.
    fn alike(
        &self,
        github: &dyn GitHub,
        repo: &Repo,
        pairs: [(&Sha, &Sha); 2],
        whole: bool,
    ) -> Result<bool> {
        let [one, other] = pairs;
        let (one, other) = thread::scope(|scope| {
            // The same pair twice is one question.
            let ahead = (one != other)
                .then(|| scope.beside(|| self.compare(github, repo, other)));
            let one = self.compare(github, repo, one);
            let other = ahead
                .map_or_else(|| self.compare(github, repo, other), ScopedAnswer::joined);
            (one, other)
        });
        let lines =
            |compared: Compared| Lines::of(&*compared.map_err(GitHubError::Kept)?, whole);
        Ok(lines(one?)? == lines(other?)?)
    }

    /// Keeps `parents` for `sha`, whole or not at all: a daemon that stops midway leaves no half of them.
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
        let first_five =
            |names: Vec<&str>| names.into_iter().take(5).collect::<Vec<_>>().join(", ");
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
        let cut: Vec<&str> = compare
            .files
            .iter()
            .filter(|f| f.patch.is_some() && f.lines().is_none())
            .map(|f| f.filename.as_str())
            .collect();
        if !cut.is_empty() {
            return Err(GitHubError::CutPatch {
                files: first_five(cut),
            });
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
    /// A read that failed before then is asked again.
    begun: Duration,
    /// What was read of a request or a branch before then is read again.
    since: Duration,
    /// Who reads a request again after a push.
    second_look: SecondLook,
}

/// Each answer by what was asked, with when it was read.
type Answered<Q, A> = Mutex<HashMap<Q, (Duration, A)>>;

/// A PR's [`Base`], or why the read did not tell it.
type KnownBase = Result<Base, Arc<GitHubError>>;

/// Each PR's, by when it was asked for; one that failed, by when that was known.
type Bases = HashMap<PullRequestRef, (Duration, KnownBase)>;

/// What a carry has read of GitHub, by the clock it was read on. Each lock but [`Read::looks`]' and [`Read::bases`]' is
/// held for no read of GitHub.
struct Read {
    /// The look at each PR that is under way, one at a time: the next finds what it read, a failure too.
    looks: Mutex<HashMap<PullRequestRef, Arc<Mutex<()>>>>,
    /// Each PR's [`Base`], from one read, or why that read did not tell it. Its lock is held through the read, which is
    /// one for all the PRs a caller expects.
    bases: Mutex<Bases>,
    /// What GitHub's events told; nothing in a carry that hears none.
    announced: Mutex<Announced>,
    /// Each commit GitHub did not find in a branch, by repository and branch.
    apart: Answered<(Repo, String, Sha), ()>,
    heads: Answered<(PullRequestRef, Sha), Vec<Sha>>,
    /// The last failed read of each PR at a commit: until it is asked again, both questions there fail with it.
    failed: Answered<(PullRequestRef, Sha), CarryError>,
    /// The merged PRs a PR stood on, by the PR, its head and its base's tip: a PR merges only as the tip moves.
    below: Mutex<LruCache<(PullRequestRef, Sha, Sha), Vec<Below>>>,
    /// Each commit found in a branch or below a head, by repository and that branch or head: it stays there.
    held: Mutex<LruCache<(Repo, String, Sha), ()>>,
    /// Each commit a branch or a head lacked, by repository and its last commit then: a commit's history never changes.
    lacked: Mutex<LruCache<(Repo, Sha, Sha), ()>>,
    /// Each answer the log was told of: each look asks again.
    told: Mutex<LruCache<Told, ()>>,
}

/// An answer that shows no carry: who tells of it, the PR and the commits asked about.
#[derive(PartialEq, Eq, Hash)]
struct Told {
    teller: &'static str,
    pr: PullRequestRef,
    commits: Vec<Sha>,
}

/// The answer about two commits, which stays as it is.
type Compared = Result<Arc<Compare>, Arc<GitHubError>>;

/// Each such answer by its repository, base and head.
type Compares = Weighed<(Repo, Sha, Sha), Compared>;

/// What is kept under a key and takes room in memory.
trait Weighs<K> {
    /// How many bytes count of it and of its `key`.
    fn weight(&self, key: &K) -> usize;
}

/// Those of the patches.
impl Weighs<(Repo, Sha, Sha)> for Compared {
    fn weight(&self, _: &(Repo, Sha, Sha)) -> usize {
        let files = self.iter().flat_map(|compare| &compare.files);
        files
            .filter_map(|file| file.patch.as_ref())
            .map(String::len)
            .sum()
    }
}

/// Answers of so many bytes at most, the least recently used one leaving first.
#[derive(Debug)]
struct Weighed<K: Hash + Eq, V> {
    kept: LruCache<K, V>,
    /// How many bytes they hold.
    bytes: usize,
    /// How many they may.
    most: usize,
}

impl Default for Compares {
    fn default() -> Compares {
        Compares::of(KEPT_COMPARES, KEPT_PATCHES)
    }
}

impl<K: Hash + Eq, V: Clone + Weighs<K>> Weighed<K, V> {
    /// Room for `count` answers that hold `most` bytes.
    fn of(count: NonZeroUsize, most: usize) -> Weighed<K, V> {
        Weighed {
            kept: LruCache::new(count),
            bytes: 0,
            most,
        }
    }

    /// The one kept for `key`.
    fn get(&mut self, key: &K) -> Option<V> {
        self.kept.get(key).cloned()
    }

    /// Keeps `answer` for `key`, and lets go of what goes past the most answers or bytes.
    fn put(&mut self, key: K, answer: V) {
        self.bytes += answer.weight(&key);
        if let Some((key, left)) = self.kept.push(key, answer) {
            self.bytes -= left.weight(&key);
        }
        while self.bytes > self.most
            && let Some((key, left)) = self.kept.pop_lru()
        {
            self.bytes -= left.weight(&key);
        }
    }
}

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
            announced: Mutex::default(),
            apart: Mutex::default(),
            heads: Mutex::default(),
            failed: Mutex::default(),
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
    second_look: Live<SecondLook>,
}

impl KeptCarry {
    /// Nothing read yet of `github`, with parents kept in `known`, timed by `clock`.
    pub fn new(
        github: Arc<dyn GitHub + Send + Sync>,
        known: Known,
        clock: SharedClock,
    ) -> KeptCarry {
        KeptCarry {
            github,
            known,
            clock,
            read: Arc::default(),
            ahead: Mutex::default(),
            second_look: Live::default(),
        }
    }

    /// Who reads a request again after a push.
    pub fn second_look(&self) -> Arc<SecondLook> {
        self.second_look.now()
    }

    /// The same, told of the repositories by `hooks`; no event came yet.
    pub fn told_by(self, hooks: Hooks) -> KeptCarry {
        *self.read.announced.enter() = Announced::by(hooks);
        self
    }

    /// The same, whose carries call a reviewer again as `second_look` says when each begins.
    pub fn looking(self, second_look: Live<SecondLook>) -> KeptCarry {
        KeptCarry {
            second_look,
            ..self
        }
    }

    /// A carry for one pass, which knows what the ones before it read and asks again for what failed before it began:
    /// what a pass leaves untold for a failed read has no later question that would tell it.
    pub fn carry(&self) -> Carry<'_> {
        Carry {
            begun: (self.clock)(),
            ..self.lent()
        }
    }

    /// A carry that knows what the ones before it read, a failure too.
    fn lent(&self) -> Carry<'_> {
        Carry {
            github: &*self.github,
            clock: Box::new(|| (self.clock)()),
            known: self.known.clone(),
            expected: Vec::new(),
            read: self.read.clone(),
            held: false,
            begun: Duration::ZERO,
            since: Duration::ZERO,
            second_look: SecondLook::clone(&self.second_look.now()),
        }
    }

    /// `ask`'s answer from a carry that knows what the ones before it read.
    pub fn lend<T>(&self, ask: impl FnOnce(&mut Carry<'_>) -> T) -> T {
        ask(&mut self.lent())
    }

    /// `ask`'s answer from a carry for who merges: what it was told or read of a request and of a branch longer than
    /// `age` ago counts for nothing, and which commit a branch holds is asked of GitHub.
    pub fn lend_anew<T>(
        &self,
        age: Duration,
        ask: impl FnOnce(&mut Carry<'_>) -> T,
    ) -> T {
        let known = self.known.clone().for_merges();
        ask(&mut Carry {
            since: (self.clock)().saturating_sub(age),
            known,
            ..self.lent()
        })
    }

    /// Takes in what an event of `repo` tells: what it moved is read again at the next ask, and what it did not stands
    /// for [`STANDS`].
    pub fn hear(&self, repo: &Repo, news: News<'_>) {
        let at = (self.clock)();
        self.read.announced.enter().hear(repo, news, at);
    }

    /// Whether an answer about `repo` that was asked for `age` ago stands until an event moves it: each since then came
    /// here, and it is no older than [`STANDS`].
    pub fn follows(&self, repo: &Repo, age: Duration) -> bool {
        let now = (self.clock)();
        now.checked_sub(age)
            .is_some_and(|asked| self.read.announced.enter().follows(repo, asked, now))
    }

    /// The time by which it hears events.
    pub fn now(&self) -> Duration {
        (self.clock)()
    }

    /// Whether `branch` of `repo` still stands where it was read at `asked`, by [`KeptCarry::now`]: each event since then came
    /// here, none told of a push to it, and the answer is no older than [`STANDS`].
    pub fn stands(&self, repo: &Repo, branch: &str, asked: Duration) -> bool {
        let announced = self.read.announced.enter();
        announced.stands(repo, branch, asked, self.now())
    }

    /// Forgets what the events told: some may not have come.
    pub fn missed(&self) {
        self.read.announced.enter().forget();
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
            begun: Duration::ZERO,
            since: Duration::ZERO,
            second_look: SecondLook::default(),
        }
    }

    /// The same, which calls a reviewer again as `second_look` says.
    pub fn looking(self, second_look: SecondLook) -> Carry<'a> {
        Carry {
            second_look,
            ..self
        }
    }

    /// While `held`, reuses each answer already read whatever its age, as a store write does with the answers read
    /// before it took the lock: a wait for the lock longer than [`FRESH`] sends no read to GitHub while every other co
    /// command waits on it. An answer not yet read is still read.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Names `prs` as the ones the caller goes on to ask about: the first of them whose base or whose
    /// head's parents are needed reads those of all in one query, and none is read before one is needed.
    pub fn expect(&mut self, prs: &[&PullRequestRef]) {
        self.expected = prs.iter().copied().cloned().collect();
    }

    /// Keeps what an answer asked for `age` ago tells of `pr`: the parents of its head, and its base where none is kept
    /// that is still reused, so that every comparison of a pass uses one commit. One that an event of `pr` moved since is
    /// reused no more. A base of another branch replaces one read before the question at once, and what was read of the PR's
    /// earlier heads goes with it.
    pub fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        let asked = (self.clock)().saturating_sub(age);
        self.alone(pr, |carry| {
            carry.keep_parents(&pr.repo, tips);
            let now = (carry.clock)();
            let mut bases = carry.read.bases.enter();
            let kept = bases.get(pr);
            let named = kept
                .and_then(|(_, kept)| kept.as_ref().ok())
                .map(|kept| &kept.branch);
            let same = named == Some(&tips.base.branch);
            let moved = named.is_some() && !same;
            let announced = carry.read.announced.enter();
            let stands = |at: Duration| {
                carry.fresh(at, now)
                    && !announced.moved(pr, at)
                    && !(moved && at <= asked)
            };
            if kept.is_some_and(|(at, _)| stands(*at)) {
                return;
            }
            drop(announced);
            bases.insert(pr.clone(), (asked, Ok(tips.base.clone())));
            drop(bases);
            if !same {
                carry.read.heads.enter().retain(|(of, _), _| of != pr);
                carry.read.failed.enter().retain(|(of, _), _| of != pr);
            }
        });
    }

    /// Whether an answer read at `at` is reused at `now`.
    fn fresh(&self, at: Duration, now: Duration) -> bool {
        at >= self.since && self.kept_at(now)(at)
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

    /// The earlier heads whose verdicts count at `sha` of `pr`, nearest first; read again after `FRESH`
    /// unless held ([`Carry::hold`]).
    pub fn heads(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<Vec<Sha>, CarryError> {
        self.alone(pr, |carry| {
            let now = (carry.clock)();
            let key = (pr.clone(), sha.clone());
            if let Some((at, heads)) = carry.read.heads.enter().get(&key)
                && carry.fresh(*at, now)
                && (carry.held || !carry.read.announced.enter().moved(pr, *at))
            {
                return Ok(heads.clone());
            }
            carry.unfailed(pr, sha)?;
            let heads = carry
                .chain(pr, sha)
                .map_err(|error| carry.fail(pr, sha, error))?;
            let kept = carry.kept_at((carry.clock)());
            let mut read = carry.read.heads.enter();
            read.retain(|_, (at, _)| kept(*at));
            read.insert(key, (now, heads.clone()));
            drop(read);
            Ok(heads)
        })
    }

    /// `look`'s answer about `pr`, once no other look at that PR is under way.
    fn alone<T>(&mut self, pr: &PullRequestRef, look: impl FnOnce(&mut Self) -> T) -> T {
        let under_way = {
            let mut looks = self.read.looks.enter();
            looks.retain(|_, look| Arc::strong_count(look) > 1);
            looks.entry(pr.clone()).or_default().clone()
        };
        let turn = under_way.enter();
        let answer = look(self);
        drop(turn);
        answer
    }

    /// The failure already read for `pr` at `sha`, reused as an answer is; one from before this carry began goes.
    fn unfailed(&self, pr: &PullRequestRef, sha: &Sha) -> Result<(), CarryError> {
        let mut failed = self.read.failed.enter();
        let Entry::Occupied(kept) = failed.entry((pr.clone(), sha.clone())) else {
            return Ok(());
        };
        let at = kept.get().0;
        if at < self.begun {
            kept.remove();
            return Ok(());
        }
        if self.fresh(at, (self.clock)()) {
            return Err(kept.get().1.clone());
        }
        Ok(())
    }

    /// Keeps `error` as the PR's at `sha`, timed after the read, which may have waited out its deadline.
    fn fail(&mut self, pr: &PullRequestRef, sha: &Sha, error: GitHubError) -> CarryError {
        let error = CarryError {
            pr: pr.clone(),
            sha: sha.clone(),
            source: Arc::new(error),
        };
        let at = (self.clock)();
        let kept = self.kept_at(at);
        let mut failed = self.read.failed.enter();
        failed.retain(|_, (at, _)| kept(*at));
        failed.insert((pr.clone(), sha.clone()), (at, error.clone()));
        drop(failed);
        error
    }

    /// Whether `teller` tells the log of `pr` and these `commits` for the first time.
    fn first(&self, teller: &'static str, pr: &PullRequestRef, commits: &[&Sha]) -> bool {
        let told = Told {
            teller,
            pr: pr.clone(),
            commits: commits.iter().copied().cloned().collect(),
        };
        self.read.told.enter().put(told, ()).is_none()
    }

    fn chain(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>> {
        let mut heads: Vec<Sha> = Vec::new();
        loop {
            let merge = heads.last().unwrap_or(sha).clone();
            match self.carried(pr, &merge) {
                Ok(None) => return Ok(heads),
                // Only forged parents entries name a sha twice, and they carry nothing.
                Ok(Some(earlier)) if earlier == *sha || heads.contains(&earlier) => {
                    return Ok(Vec::new())
                }
                Ok(Some(earlier)) => heads.push(earlier),
                Err(error) if error.answered() => {
                    if self.first("chain", pr, &[sha]) {
                        tracing::warn!(
                            %pr,
                            %sha,
                            %error,
                            "co_github::Carry::chain: the answer shows no merge, so no earlier head's verdict counts at \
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
    pub fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        let Some(read_on) = &verdict.base_sha else {
            return Ok(false);
        };
        self.shown(pr, verdict, &[read_on], |carry| {
            let base = carry.base(pr)?;
            carry.holds(&pr.repo, &base.branch, &base.tip, read_on)
        })
    }

    /// Whether the base tip `after` was given on holds the one `before` was given on; no where either names none. The
    /// failure of a read is kept with the commit `after` was given at.
    pub fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, CarryError> {
        let (Some(old), Some(new)) = (&before.base_sha, &after.base_sha) else {
            return Ok(false);
        };
        self.shown(pr, after, &[old, new], |carry| {
            carry.holds(&pr.repo, new.as_str(), new, old)
        })
    }

    /// `held` of the base `verdict` was given on, which looks at `bases`; no where the answer does not show it.
    fn shown(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
        bases: &[&Sha],
        held: impl FnOnce(&mut Self) -> Result<bool>,
    ) -> Result<bool, CarryError> {
        let Some(given) = &verdict.sha else {
            return Ok(false);
        };
        self.alone(pr, |carry| {
            carry.unfailed(pr, given)?;
            match held(carry) {
                Ok(held) => Ok(held),
                Err(error) if error.answered() => {
                    if carry.first("shown", pr, &[&[given], bases].concat()) {
                        tracing::warn!(
                            %pr,
                            %given,
                            %error,
                            "co_github::Carry::shown: GitHub does not show that the base holds the one a verdict was \
                             given on, so the verdict does not count"
                        );
                    }
                    Ok(false)
                }
                Err(error) => Err(carry.fail(pr, given, error)),
            }
        })
    }

    /// Whether `line`, a branch or a head whose last commit is `tip`, holds `sha`.
    fn holds(&self, repo: &Repo, line: &str, tip: &Sha, sha: &Sha) -> Result<bool> {
        let key = (repo.clone(), line.to_owned(), sha.clone());
        // Neither says when it was read.
        let anew = self.since > Duration::ZERO;
        if sha == tip || !anew && self.read.held.enter().get(&key).is_some() {
            return Ok(true);
        }
        let lacked = (repo.clone(), tip.clone(), sha.clone());
        if !anew && self.read.lacked.enter().get(&lacked).is_some() {
            return Ok(false);
        }
        let held = self.known.holds(self.github, repo, tip, sha)?;
        if held {
            self.read.held.enter().put(key, ());
        } else {
            self.read.lacked.enter().put(lacked, ());
        }
        Ok(held)
    }

    /// Whether the branch of `base` holds `sha`, which a head of the PR merged. The copies are asked about the base's
    /// tip: GitHub names it anew with each push of the PR, so it holds what that head took from the branch. GitHub is
    /// asked about the branch as it stands, and its no stands until a push to it, where events come.
    fn in_branch(&self, repo: &Repo, base: &Base, sha: &Sha) -> Result<bool> {
        let Base { branch, tip } = base;
        if self.known.copies().is_some() {
            return self.holds(repo, branch, tip, sha);
        }
        let key = (repo.clone(), branch.clone(), sha.clone());
        let now = (self.clock)();
        let apart = self.read.apart.enter().get(&key).map(|(asked, ())| *asked);
        if apart.is_some_and(|asked| {
            asked >= self.since && self.stood(repo, branch, asked, now)
        }) {
            return Ok(false);
        }
        let held = self
            .github
            .contains(repo, sha, &format!("refs/heads/{branch}"))?;
        if !held {
            let mut apart = self.read.apart.enter();
            apart.retain(|_, (asked, ())| now.saturating_sub(*asked) < STANDS);
            apart.insert(key, (now, ()));
        }
        Ok(held)
    }

    /// Whether no push has moved `branch` since `asked`, and an event would have told.
    fn stood(&self, repo: &Repo, branch: &str, asked: Duration, now: Duration) -> bool {
        self.read.announced.enter().stands(repo, branch, asked, now)
    }

    /// The head `merge` carries on `pr`, or None.
    fn carried(&mut self, pr: &PullRequestRef, merge: &Sha) -> Result<Option<Sha>> {
        let repo = &pr.repo;
        if self.known.parents(repo, merge).is_none() && self.expected.contains(pr) {
            // One question for all of the expected PRs keeps the parents of their heads too. What it does not tell is asked
            // for below, and a failure stands for whoever needs the base.
            drop(self.base(pr));
        }
        let parents = self.parents(repo, merge)?;
        let [head, merged] = parents.as_slice() else {
            return Ok(None);
        };
        let base = self.base(pr)?;
        let by_github = self.known.copies().is_none();
        let key = (
            repo.to_owned(),
            base.branch.clone(),
            merge.clone(),
            by_github,
        );
        if let Some(judged) = JUDGED.enter().get(&key) {
            return Ok(judged.clone());
        }
        // Nearly every merge took the base in, so its lines are asked for beside that.
        let (github, known) = (self.github, &self.known);
        let (held, alike) = thread::scope(|scope| {
            let alike = scope.beside(|| {
                known.alike(github, repo, [(merged, merge), (merged, head)], false)
            });
            (self.in_branch(repo, &base, merged), alike.joined())
        });
        if !held? {
            return Ok(None);
        }
        let kept = alike? && self.alike(repo, [(head, merge), (head, merged)], false)?;
        let judged = kept.then(|| head.clone());
        JUDGED.enter().insert(key, judged.clone());
        Ok(judged)
    }

    /// Whether a verdict given at another commit read the PR's own lines as they are at `sha`, against the base GitHub
    /// compares it with now, which can lag behind the branch's tip ([`Base::tip`]): against the base it was given on
    /// (`same`), or against a PR below that has merged since (`landed`). A verdict with no recorded base tip, or an
    /// answer without those lines, is no.
    pub fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        let Some(given) = &verdict.sha else {
            return Ok(false);
        };
        let Some(base_sha) = &verdict.base_sha else {
            return Ok(false);
        };
        self.alone(pr, |carry| {
            carry.unfailed(pr, sha)?;
            let kept = carry.base(pr).and_then(|base| {
                Ok(carry.same(&pr.repo, &base.tip, sha, verdict)? || carry.landed(pr, &base, sha, verdict)?)
            });
            match kept {
                Ok(same) => Ok(same),
                Err(error) if error.answered() => {
                    if carry.first("kept", pr, &[sha, given, base_sha]) {
                        tracing::warn!(
                            %pr,
                            %sha,
                            %given,
                            %error,
                            "co_github::Carry::kept: the answer does not show the PR's lines, so the verdict given at \
                             another commit does not count at this one"
                        );
                    }
                    Ok(false)
                }
                Err(error) => Err(carry.fail(pr, sha, error)),
            }
        })
    }

    /// Whether the PR's patch from base tip `tip` to `head` is the one from the base tip the verdict recorded to the
    /// commit it was given at: what its reviewer read, in the same place, whatever base or commits lie between. Either
    /// every line and hunk header is alike and the base changed no file of the PR between the two tips, or each line it
    /// adds or takes out stands where the base's own change moved it ([`Carry::placed`]). No for a verdict with no
    /// recorded base tip.
    pub fn same(
        &mut self,
        repo: &Repo,
        tip: &Sha,
        head: &Sha,
        verdict: &Verdict,
    ) -> Result<bool> {
        let (Some(given), Some(base)) = (&verdict.sha, &verdict.base_sha) else {
            return Ok(false);
        };
        if self.alike(repo, [(tip, head), (base, given)], true)? {
            if base == tip {
                return Ok(true);
            }
            let now = self.lines(repo, tip, head, true)?;
            let moved = self.compare(repo, base, tip)?;
            if moved.paths().is_disjoint(&now.paths()) {
                return Ok(true);
            }
        }
        self.placed(repo, (base, given), (tip, head))
    }

    /// Whether the PR makes the same edits in both compares, each of a base tip and a head, where the later one starts
    /// from a commit that holds the start of the earlier one: a merge of the base whose conflicts were solved with no
    /// line of the PR changed.
    fn placed(
        &mut self,
        repo: &Repo,
        then: (&Sha, &Sha),
        now: (&Sha, &Sha),
    ) -> Result<bool> {
        let read = self.told_apart(repo, then, now)?;
        Ok(read.is_some_and(|[then, now, between]| {
            then.makes_the_edits_of(&now, Some(&between))
        }))
    }

    /// The two compares, each of a base tip and a head, and what the base changed between their starts; none where the
    /// later one starts from a commit that lacks the start of the earlier one.
    fn told_apart(
        &mut self,
        repo: &Repo,
        then: (&Sha, &Sha),
        now: (&Sha, &Sha),
    ) -> Result<Option<[Arc<Compare>; 3]>> {
        let (then, now) = (
            self.compare(repo, then.0, then.1)?,
            self.compare(repo, now.0, now.1)?,
        );
        let (Ok(from), Ok(to)) = (
            then.merge_base.parse::<Sha>(),
            now.merge_base.parse::<Sha>(),
        ) else {
            return Ok(None);
        };
        let between = match from == to {
            true => Arc::new(Compare {
                files: Vec::new(),
                merge_base: from.to_string(),
            }),
            false => self.compare(repo, &from, &to)?,
        };
        Ok((between.merge_base == from.as_str()).then_some([then, now, between]))
    }

    /// What `pr` changes otherwise at `sha` than where `verdict` was given; none for a verdict with no recorded base
    /// tip, or where the answer does not show it.
    pub fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, CarryError> {
        let (Some(given), Some(base)) = (&verdict.sha, &verdict.base_sha) else {
            return Ok(None);
        };
        self.alone(pr, |carry| {
            carry.unfailed(pr, sha)?;
            let read = carry
                .base(pr)
                .and_then(|now| carry.told_apart(&pr.repo, (base, given), (&now.tip, sha)));
            match read {
                Ok(read) => Ok(read.map(|[then, now, between]| {
                    let step = then.step_to(&now, Some(&between));
                    carry
                        .second_look
                        .read_by(verdict.role.as_str(), &pr.repo, step)
                })),
                Err(error) if error.answered() => {
                    if carry.first("step", pr, &[sha, given, base]) {
                        tracing::warn!(
                            %pr,
                            %sha,
                            %given,
                            %error,
                            "co_github::Carry::step: the answer does not show what changed since a verdict, so its \
                             reviewer reads the request again"
                        );
                    }
                    Ok(None)
                }
                Err(error) => Err(carry.fail(pr, sha, error)),
            }
        })
    }

    /// Whether the PR stood on another at the commit the verdict was given at, that one has merged since, and the PR's
    /// patch against the base's tip is now the one it had on top of the other's head, as [`Carry::same`] compares two.
    /// While the other is open nothing is kept, since its lines would reach the base through this PR unread; nor where
    /// the base or `head` lacks what it merged as, since the patch then holds its lines too.
    /// The verdict was given on the base branch or on the other PR. Where two merged ones fit, nothing says which it
    /// stood on, so nothing is kept either.
    fn landed(
        &mut self,
        pr: &PullRequestRef,
        base: &Base,
        head: &Sha,
        verdict: &Verdict,
    ) -> Result<bool> {
        let (Some(given), Some(read_on)) = (&verdict.sha, &verdict.base_sha) else {
            return Ok(false);
        };
        let repo = &pr.repo;
        let below = self.below(pr, base, head)?;
        if below.is_empty() {
            return Ok(false);
        }
        let now = self.lines(repo, &base.tip, head, true)?;
        let mut fits = 0;
        for below in below {
            if now != self.lines(repo, &below.head, given, true)? {
                continue;
            }
            let other = &below.head;
            if !self.holds(repo, other.as_str(), other, read_on)?
                && !self.holds(repo, &base.branch, &base.tip, read_on)?
            {
                continue;
            }
            // It merged as it was read, with nothing edited on the way in.
            let (onto, merged) = (&below.onto, &below.landed);
            if self.lines(repo, onto, merged, false)?
                != self.lines(repo, onto, &below.head, false)?
            {
                continue;
            }
            // What else moved since the verdict: the PR below, the base before it merged, and the base after.
            let moves = [
                (given, &below.head),
                (&below.head, onto),
                (merged, &base.tip),
            ];
            let mut apart = true;
            for (from, to) in moves {
                apart &= self
                    .compare(repo, from, to)?
                    .paths()
                    .is_disjoint(&now.paths());
            }
            fits += usize::from(apart);
        }
        Ok(fits == 1)
    }

    /// The other PRs merged into `base` that commits of `pr` belong to: a PR holds the commits of one it stood on.
    fn below(
        &mut self,
        pr: &PullRequestRef,
        base: &Base,
        head: &Sha,
    ) -> Result<Vec<Below>> {
        let key = (pr.clone(), head.clone(), base.tip.clone());
        if let Some(kept) = self.read.below.enter().get(&key) {
            return Ok(kept.clone());
        }
        let mut below = Vec::new();
        for other in self.github.merged_below(pr)? {
            if other.base != base.branch {
                continue;
            }
            if let Some(onto) = self.parents(&pr.repo, &other.landed)?.into_iter().next()
            {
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

    /// Keeps the parents that `tips` names of its head, where none are kept.
    fn keep_parents(&self, repo: &Repo, tips: &Tips) {
        if self.known.parents(repo, &tips.head).is_none() {
            self.known.keep_parents(repo, &tips.head, &tips.parents);
        }
    }

    /// The parents of `sha`, kept past a restart once read.
    fn parents(&self, repo: &Repo, sha: &Sha) -> Result<Vec<Sha>> {
        if let Some(parents) = self.known.parents(repo, sha) {
            return Ok(parents);
        }
        let parents = self.github.parents(repo, sha)?;
        self.known.keep_parents(repo, sha, &parents);
        Ok(parents)
    }

    /// The base of `pr` in `bases` that stands at `now`: past [`FRESH`] only one that the events bear out.
    fn known_base<'b>(
        &self,
        bases: &'b Bases,
        pr: &PullRequestRef,
        now: Duration,
    ) -> Option<&'b KnownBase> {
        let (asked, base) = bases.get(pr)?;
        if base.is_err() && *asked < self.begun {
            return None;
        }
        if self.held {
            return Some(base);
        }
        let announced = self.read.announced.enter();
        let stands = || {
            let read = base.as_ref().ok();
            announced.follows(&pr.repo, *asked, now)
                && read.is_some_and(|read| !announced.contradicts(pr, read))
        };
        let known = *asked >= self.since
            && !announced.moved(pr, *asked)
            && (self.fresh(*asked, now) || stands());
        known.then_some(base)
    }

    /// The PR's [`Base`], read once per `FRESH` unless held, or [`STANDS`] where events come, so every comparison of a
    /// pass uses one tip.
    /// The read takes the bases of the expected PRs along and keeps the parents of every head. One that fails or leaves a
    /// PR out is kept as an answer is, so a pass asks a GitHub that refuses once and not for each PR.
    fn base(&mut self, pr: &PullRequestRef) -> Result<Base> {
        let read = self.read.clone();
        let mut bases = read.bases.enter();
        let now = (self.clock)();
        if let Some(base) = self.known_base(&bases, pr, now) {
            return base.clone().map_err(GitHubError::Kept);
        }
        let due = self
            .expected
            .iter()
            .filter(|pr| self.known_base(&bases, pr, now).is_none());
        let asked: BTreeSet<&PullRequestRef> = due.chain([pr]).collect();
        let asked: Vec<PullRequestRef> = asked.into_iter().cloned().collect();
        let (named, unread) = Answers::of(self.github.tips(&asked), &asked).apart();
        for (pr, tips) in &named {
            self.keep_parents(&pr.repo, tips);
        }
        let at = (self.clock)();
        let told = |pr: &PullRequestRef| match (named.get(pr), unread.why(pr)) {
            (Some(tips), _) => Ok(tips.base.clone()),
            (None, Some(error)) => Err(Arc::clone(error)),
            // GitHub also names none to a login that does not see the repository, and in a part of an answer.
            (None, None) => Err(Arc::new(GitHubError::Failed {
                command: "gh api graphql".to_owned(),
                stderr: format!("GitHub names no base of {pr}"),
            })),
        };
        bases.retain(|_, (at, _)| self.held || now.saturating_sub(*at) < STANDS);
        // What an event moves during the read is read again; how long a failure stands counts from its answer.
        let one = |pr: &PullRequestRef| {
            let base = told(pr);
            (if base.is_ok() { now } else { at }, base)
        };
        bases.extend(asked.iter().map(|asked| (asked.clone(), one(asked))));
        drop(bases);
        told(pr).map_err(GitHubError::Kept)
    }

    /// The tip of the base that `pr` is compared with.
    pub fn tip(&mut self, pr: &PullRequestRef) -> Result<Sha> {
        self.base(pr).map(|base| base.tip)
    }

    fn alike(&self, repo: &Repo, pairs: [(&Sha, &Sha); 2], whole: bool) -> Result<bool> {
        self.known.alike(self.github, repo, pairs, whole)
    }

    fn lines(
        &mut self,
        repo: &Repo,
        base: &Sha,
        head: &Sha,
        whole: bool,
    ) -> Result<Lines> {
        let compare = self.compare(repo, base, head)?;
        Lines::of(&compare, whole)
    }

    fn compare(&mut self, repo: &Repo, base: &Sha, head: &Sha) -> Result<Arc<Compare>> {
        self.known
            .compare(self.github, repo, (base, head))?
            .map_err(GitHubError::Kept)
    }
}

/// A read that tells which earlier verdicts count at a PR's commit got no answer.
#[derive(Clone, Debug, Error)]
#[error("which earlier verdicts count on {pr} at {sha} is not known: {source}")]
pub struct CarryError {
    /// The PR.
    pub pr: PullRequestRef,
    /// The commit asked about.
    pub sha: Sha,
    /// The read that failed.
    pub source: Arc<GitHubError>,
}

impl Refuses for CarryError {}

/// What tells a task's ballot which earlier heads' verdicts count at a PR's commit.
pub trait Carries {
    /// Why an answer was not read; [`Infallible`] for a carry that reads nothing.
    type Error: Error + 'static;

    /// The earlier heads whose verdicts count at `sha` of `pr`, nearest first.
    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, Self::Error>;
    /// Whether `verdict`, given at another commit, still counts at `sha` of `pr`.
    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, Self::Error>;
    /// What `pr` changes otherwise at `sha` than where `verdict` was given, where that tells who reads it again; none
    /// where every reviewer does.
    fn step(
        &mut self,
        _pr: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<Option<Step>, Self::Error> {
        Ok(None)
    }
    /// Whether the base `verdict` was given on is in the base branch `pr` has now. An approve given on
    /// another branch counts at no commit by its head alone.
    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, Self::Error>;
    /// Whether the base `after` was given on holds the one `before` was given on.
    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, Self::Error>;
    /// While `held`, reuses each answer already read whatever its age, so a store write asks GitHub nothing its read
    /// before the lock already answered.
    fn hold(&mut self, held: bool);
    /// Names `prs` as the ones asked about next, so that one query can answer for all.
    fn expect(&mut self, prs: &[&PullRequestRef]);
    /// Takes what an answer of GitHub asked for `age` ago tells of `pr`, so that it is not asked again.
    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration);
}

impl Carries for Carry<'_> {
    type Error = CarryError;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        Carry::heads(self, pr, sha)
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        Carry::kept(self, pr, sha, verdict)
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, CarryError> {
        match self.second_look.enforce_reviews {
            true => Ok(None),
            false => Carry::step(self, pr, sha, verdict),
        }
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        Carry::on_base(self, pr, verdict)
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, CarryError> {
        Carry::reads_on(self, pr, before, after)
    }

    fn hold(&mut self, held: bool) {
        Carry::hold(self, held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        Carry::expect(self, prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        Carry::told(self, pr, tips, age);
    }
}

/// A carry that tells each step, whether or not every reviewer reads the request again.
pub struct Measured<'m, 'a>(pub &'m mut Carry<'a>);

impl Carries for Measured<'_, '_> {
    type Error = CarryError;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        self.0.heads(pr, sha)
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        self.0.kept(pr, sha, verdict)
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, CarryError> {
        Carry::step(self.0, pr, sha, verdict)
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        self.0.on_base(pr, verdict)
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, CarryError> {
        self.0.reads_on(pr, before, after)
    }

    fn hold(&mut self, held: bool) {
        self.0.hold(held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        self.0.expect(prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.0.told(pr, tips, age);
    }
}

/// A carry that carries nothing: each verdict counts only at the commit it was given at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoCarry;

impl Carries for NoCarry {
    type Error = Infallible;

    fn heads(
        &mut self,
        _pr: &PullRequestRef,
        _sha: &Sha,
    ) -> Result<Vec<Sha>, Infallible> {
        Ok(Vec::new())
    }

    fn kept(
        &mut self,
        _pr: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(false)
    }

    /// It knows no base, so a verdict counts at its own commit whatever it was given on.
    fn on_base(
        &mut self,
        _pr: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _pr: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    /// It keeps no answer to hold.
    fn hold(&mut self, _held: bool) {}

    /// It asks GitHub nothing.
    fn expect(&mut self, _prs: &[&PullRequestRef]) {}

    /// It compares nothing.
    fn told(&mut self, _pr: &PullRequestRef, _tips: &Tips, _age: Duration) {}
}

impl<C: Carries + ?Sized> Carries for Box<C> {
    type Error = C::Error;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, C::Error> {
        (**self).heads(pr, sha)
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        (**self).kept(pr, sha, verdict)
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, C::Error> {
        (**self).step(pr, sha, verdict)
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        (**self).on_base(pr, verdict)
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, C::Error> {
        (**self).reads_on(pr, before, after)
    }

    fn hold(&mut self, held: bool) {
        (**self).hold(held);
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        (**self).expect(prs);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        (**self).told(pr, tips, age);
    }
}

/// A carry where there is one; none carries nothing, as [`NoCarry`] does.
impl<C: Carries> Carries for Option<C> {
    type Error = C::Error;

    fn heads(&mut self, pr: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, C::Error> {
        self.as_mut()
            .map_or(Ok(Vec::new()), |carry| carry.heads(pr, sha))
    }

    fn kept(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        self.as_mut()
            .map_or(Ok(false), |carry| carry.kept(pr, sha, verdict))
    }

    fn step(
        &mut self,
        pr: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<Option<Step>, C::Error> {
        self.as_mut()
            .map_or(Ok(None), |carry| carry.step(pr, sha, verdict))
    }

    fn on_base(
        &mut self,
        pr: &PullRequestRef,
        verdict: &Verdict,
    ) -> Result<bool, C::Error> {
        self.as_mut()
            .map_or(Ok(true), |carry| carry.on_base(pr, verdict))
    }

    fn reads_on(
        &mut self,
        pr: &PullRequestRef,
        before: &Verdict,
        after: &Verdict,
    ) -> Result<bool, C::Error> {
        self.as_mut()
            .map_or(Ok(true), |carry| carry.reads_on(pr, before, after))
    }

    fn hold(&mut self, held: bool) {
        if let Some(carry) = self {
            carry.hold(held);
        }
    }

    fn expect(&mut self, prs: &[&PullRequestRef]) {
        if let Some(carry) = self {
            carry.expect(prs);
        }
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        if let Some(carry) = self {
            carry.told(pr, tips, age);
        }
    }
}
