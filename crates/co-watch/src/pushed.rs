//! What clippy says of a commit that a member is about to push: the push hands its files over, and the daemon builds them
//! in the folder of their branch. That one build gives the index of the request's head too.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Condvar,
        Mutex,
        atomic::AtomicUsize,
    },
    thread,
    time::Duration,
};

use co_callers::{
    NoIndex,
    Reading,
    Remarks,
    Shelf,
    Why,
};
use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    IfThere as _,
    Repo,
    Sha,
    System,
    Whole as _,
    daemon::{
        HeldAsk,
        Route,
        Serves,
    },
};
use co_run::Lanes;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    callersindex::{
        Built,
        CallersIndexError,
        Compiles,
        IndexNews,
        Pace,
        Place,
        Unmade,
    },
    pointed::{
        Handed,
        Pointed,
        PointedError,
    },
};

/// The folder of what the pushes hand over, below that of the members, and of the copies that the daemon makes of it, below
/// its own.
const PUSHED: &str = "pushed";
/// How long the daemon holds an answer back for a build: then the push asks again.
const WAITS: Duration = Duration::from_secs(60);
/// How many pushes the daemon holds an answer back from at once.
const MOST_WAIT: usize = 16;
/// How long the way of an ask to the daemon and back may take.
const REACHES: Duration = Duration::from_secs(5);

/// The folder in which the commits of a branch are built. It is told by a digest: what a branch is called stands in no path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BranchFolder(u64);

impl BranchFolder {
    /// How each of their names begins.
    pub const BEGINS: &'static str = "branch-";

    /// That of `branch`.
    pub fn of(branch: &str) -> BranchFolder {
        let digest = Sha256::digest(branch);
        let first = digest.iter().take(8);
        BranchFolder(first.fold(0, |all, byte| all << 8 | u64::from(*byte)))
    }
}

impl fmt::Display for BranchFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{:016x}", BranchFolder::BEGINS, self.0)
    }
}

/// A commit that is about to be pushed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pushed {
    /// It, and the commit of the main branch where its branch began.
    pub change: Pointed,
    /// The branch that it goes to.
    pub branch: String,
}

impl Pushed {
    fn handed(&self) -> Handed<'_> {
        Handed {
            change: &self.change,
            top: PUSHED,
        }
    }

    /// Hands it over from `clone`, below `members`.
    pub fn hand_over(
        &self,
        clone: &Path,
        members: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<(), PointedError> {
        self.handed().hand_over(clone, members, runner)
    }

    /// How long the caller waits for the answer: past the longest that the daemon holds it back.
    pub const DEADLINE: Duration = WAITS.saturating_add(REACHES);
}

/// What the daemon answers of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Looked {
    /// It is not known: it is to be handed over.
    Unknown,
    /// Its build goes on or waits.
    UnderWay,
    /// Clippy looked at it.
    Said(Remarks),
    /// This machine does not say what clippy finds, and why.
    NotHere(String),
}

/// `callers.clippy`: what clippy says of a commit that is about to be pushed. Where it was handed over, the answer comes with
/// the end of its build, or after a while.
pub struct ClippyRoute;

impl Route for ClippyRoute {
    const NAME: &'static str = "callers.clippy";
    type Ask = Pushed;
    type Answer = Looked;
    const WRITES: bool = false;
}

/// The branches that commits are built of, each in its repository.
type Branch = (Repo, BranchFolder);

/// The last commit of a branch that was handed over.
#[derive(Clone, Debug)]
struct Job {
    head: Sha,
    /// How its build ended; none while it goes on or waits.
    ended: Option<Looked>,
}

/// The builds of what is about to be pushed: one at a time for each repository, whose pushes go before all else there.
pub struct PushBuilds {
    /// The daemon's folder.
    state: PathBuf,
    /// The folder of the members' own files.
    members: PathBuf,
    compiler: Arc<dyn Compiles>,
    /// Has the duty go on with what gave way.
    news: Arc<IndexNews>,
    jobs: Mutex<BTreeMap<Branch, Job>>,
    ended: Condvar,
    /// Held by whoever builds a push of the repository.
    turns: Mutex<BTreeMap<Repo, Arc<Mutex<()>>>>,
}

impl PushBuilds {
    /// Those below `state`, of what stands below `members`. What an earlier daemon copied goes.
    pub fn of(
        (state, members): (PathBuf, PathBuf),
        compiler: Arc<dyn Compiles>,
        news: Arc<IndexNews>,
    ) -> PushBuilds {
        let copies = state.join(PUSHED);
        if let Err(error) = fs::remove_dir_all(&copies).if_there() {
            let copies = copies.display();
            tracing::warn!(%copies, %error, "the copies of earlier pushes stay");
        }
        PushBuilds {
            state,
            members,
            compiler,
            news,
            jobs: Mutex::default(),
            ended: Condvar::new(),
            turns: Mutex::default(),
        }
    }

    /// What is kept of the commit of `change`; none where it is to be built.
    fn kept(&self, change: &Pointed) -> Result<Option<Looked>, PointedError> {
        let shelf = Shelf::of(&self.state, &change.repo);
        if let Some(remarks) = shelf.remarks(&change.head)? {
            return Ok(Some(Looked::Said(remarks)));
        }
        let reading = shelf.note(&change.head)?.map(|note| note.reading);
        Ok(match reading {
            Some(Reading::None(NoIndex::Never(Why::Hindered(why)))) => {
                Some(Looked::Said(Remarks::nothing_read(why)))
            }
            Some(Reading::None(NoIndex::Never(Why::NoCode))) => {
                Some(Looked::Said(Remarks::default()))
            }
            _ => None,
        })
    }

    /// Has `pushed` be the last commit of its branch, and builds it on a thread of its own where it was handed over; false
    /// where it was not.
    fn begin(self: &Arc<Self>, branch: &Branch, pushed: &Pushed) -> io::Result<bool> {
        let head = &pushed.change.head;
        let mut jobs = self.jobs.lock().whole();
        if jobs
            .get(branch)
            .is_some_and(|job| job.head == *head && job.ended.is_none())
        {
            return Ok(true);
        }
        if !pushed.handed().waits(&self.members) {
            return Ok(false);
        }
        let (builds, of, what) = (Arc::clone(self), branch.clone(), pushed.clone());
        let named = thread::Builder::new().name("co push's build".to_owned());
        named.spawn(move || builds.build(&of, &what))?;
        let job = Job {
            head: head.clone(),
            ended: None,
        };
        jobs.insert(branch.clone(), job);
        // Whoever waits for the one before hears that this one took its place.
        drop(jobs);
        self.ended.notify_all();
        Ok(true)
    }

    /// Whether `head` is still the last commit of `branch`.
    fn is_last(&self, branch: &Branch, head: &Sha) -> bool {
        let jobs = self.jobs.lock().whole();
        jobs.get(branch).is_some_and(|job| job.head == *head)
    }

    /// Builds `pushed`, and then the commit where its branch began where that has no list of tests: what a change reaches is
    /// told by the two.
    fn build(&self, branch: &Branch, pushed: &Pushed) {
        let Pushed { change, .. } = pushed;
        let git_dir = self
            .state
            .join(PUSHED)
            .join(format!("{}-{}.git", branch.1, change.head));
        let runner = System::default();
        let copied = pushed.handed().copied(&self.members, git_dir, &runner);
        let built = AssertUnwindSafe(|| match &copied {
            Ok(copy) => self.head(branch, change, &copy.git_dir),
            Err(error) => Ok(Looked::NotHere(error.to_string())),
        });
        let looked = match panic::catch_unwind(built) {
            Ok(Ok(looked)) => looked,
            Ok(Err(error)) => Looked::NotHere(error.to_string()),
            Err(_) => Looked::NotHere("its build panicked".to_owned()),
        };
        if let Err(error) = pushed.handed().let_go(&self.members) {
            tracing::warn!(%error, "what a push handed over stays");
        }
        let mut jobs = self.jobs.lock().whole();
        if let Some(job) = jobs.get_mut(branch).filter(|job| job.head == change.head) {
            job.ended = Some(looked);
        }
        drop(jobs);
        self.ended.notify_all();
        if let Ok(copy) = &copied
            && let Err(error) = self.base(change, &copy.git_dir)
        {
            let (repo, base) = (&change.repo, &change.base);
            tracing::warn!(%repo, %base, %error, "the commit before a pushed branch was not built");
        }
        self.news.point();
    }

    /// Builds the commit of `change`, which the repository at `copy` holds, once no other push of the repository is built. A
    /// newer commit of the branch that came meanwhile takes its place.
    fn head(
        &self,
        branch: &Branch,
        change: &Pointed,
        copy: &Path,
    ) -> Result<Looked, CallersIndexError> {
        let Pointed { repo, base, head } = change;
        let turn = Arc::clone(self.turns.lock().whole().entry(repo.clone()).or_default());
        let turn = turn.lock().whole();
        if !self.is_last(branch, head) {
            return Ok(Looked::NotHere(
                "a newer commit of its branch took its place".to_owned(),
            ));
        }
        self.compiler.yields(repo);
        let at = (Place::Branch(branch.1), Pace::Awaited);
        let made = self.compiler.index(repo, at, copy, head);
        drop(turn);
        // What may pass is not kept: the head of the request is tried again at once.
        if let Err(why @ (Unmade::ForNow(_) | Unmade::Stopped)) = &made {
            return Ok(Looked::NotHere(why.to_string()));
        }
        let shelf = Shelf::of(&self.state, repo);
        let base = (base != head).then_some(base);
        let built = Built {
            shelf: &shelf,
            now: Timestamp::now(),
        };
        built.keep(made, (head, base))?;
        Ok(self.kept(change)?.unwrap_or_else(|| {
            Looked::NotHere("a part of it was not looked at".to_owned())
        }))
    }

    /// Builds the commit where the branch of `change` began, where it has no list of tests. The next push stops it.
    fn base(&self, change: &Pointed, copy: &Path) -> Result<(), CallersIndexError> {
        let Pointed { repo, base, head } = change;
        let shelf = Shelf::of(&self.state, repo);
        let now = Timestamp::now();
        if base == head || !shelf.is_due(base, None, now)? && !shelf.lacks_tests(base)? {
            return Ok(());
        }
        let at = (Place::Main, Pace::Awaited);
        let made = self.compiler.index(repo, at, copy, base);
        let built = Built { shelf: &shelf, now };
        built.keep(made, (base, None)).map(drop)
    }
}

/// Answers [`ClippyRoute`].
pub struct ClippyServed {
    /// The settings, which name the repositories whose commits it builds.
    pub build: Build,
    /// The builds.
    pub builds: Arc<PushBuilds>,
    /// How many wait for the end of one now.
    pub waiting: AtomicUsize,
}

/// Why it gives no answer.
#[derive(Debug, thiserror::Error)]
pub enum ClippyError {
    /// The indexes gave none, or what was handed over did not read.
    #[error(transparent)]
    Pointed(#[from] PointedError),
    /// No thread began for the build.
    #[error("no thread for the build of a push: {0}")]
    Thread(io::Error),
    /// The settings do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
}

impl Serves for ClippyServed {
    type Route = ClippyRoute;
    type Error = ClippyError;

    fn serve(&self, pushed: Pushed) -> Result<Looked, ClippyError> {
        let builds = &self.builds;
        let (repo, head) = (&pushed.change.repo, &pushed.change.head);
        // The build reads the commit as our own code, so nobody but the settings says which repositories are ours.
        let lanes = Lanes::if_there(&self.build)?;
        if !lanes.is_some_and(|lanes| lanes.has_clippy_here(repo)) {
            return Ok(Looked::NotHere(format!(
                "`clippy` in the row of {repo} in lanes.toml does not say `here`"
            )));
        }
        if let Some(kept) = builds.kept(&pushed.change)? {
            return Ok(kept);
        }
        let branch = (repo.clone(), BranchFolder::of(&pushed.branch));
        if !builds
            .begin(&branch, &pushed)
            .map_err(ClippyError::Thread)?
        {
            return Ok(Looked::Unknown);
        }
        // Each that waits holds a thread of the daemon: one too many is told at once that the build goes on.
        let held = HeldAsk::of(&self.waiting, MOST_WAIT).ok();
        let longest = match held {
            Some(_) => WAITS,
            None => Duration::ZERO,
        };
        let goes_on = |jobs: &mut BTreeMap<Branch, Job>| {
            jobs.get(&branch)
                .is_some_and(|job| job.head == *head && job.ended.is_none())
        };
        let waited =
            builds
                .ended
                .wait_timeout_while(builds.jobs.lock().whole(), longest, goes_on);
        let (jobs, _) = waited.whole();
        Ok(match jobs.get(&branch) {
            Some(job) if job.head == *head => {
                job.ended.clone().unwrap_or(Looked::UnderWay)
            }
            _ => {
                Looked::NotHere("a newer commit of its branch took its place".to_owned())
            }
        })
    }
}
