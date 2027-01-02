//! What clippy says of a commit that a member is about to push: the push hands its files over, and the daemon builds them
//! in the folder of their branch. That one build gives the index of the request's head too.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    ops::ControlFlow,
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
        OnceLock,
        atomic::AtomicUsize,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Files,
    NoIndex,
    Readers,
    Reading,
    Remarks,
    Shelf,
    ShelfError,
    Why,
};
use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    Repo,
    RunError,
    Sha,
    System,
    Whole as _,
    daemon::{
        HeldAsk,
        Route,
        Serves,
    },
};
use co_github::{
    GitHub,
    GitHubError,
    Mirrors,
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
        Commits,
        Compiles,
        IndexNews,
        Place,
        Reviewed,
        ToRead,
        Unmade,
    },
    pointed::{
        Handed,
        Pointed,
        PointedError,
    },
    turns::Waiting,
};

/// The folder of what the pushes hand over, below that of the members, and of the copies that the daemon makes of it, below
/// its own.
pub(crate) const PUSHED: &str = "pushed";
/// How long the daemon holds an answer back for its looks and a build: then the push asks again.
const WAITS: Duration = Duration::from_secs(60);
/// How long the fetch of our branches may take: with the question to GitHub before it, it ends within [`WAITS`].
const FETCHES: Duration = Duration::from_secs(30);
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
    /// Each commit of it that the main branch lacks.
    pub commits: BTreeSet<Sha>,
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

    /// How long a push waits for the build of its commit: past the longest that one takes, with one before it.
    pub const LONGEST: Duration = Duration::from_secs(15 * 60);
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

impl Looked {
    fn replaced() -> Looked {
        Looked::NotHere("a newer commit of its branch took its place".to_owned())
    }

    fn in_part() -> Looked {
        Looked::NotHere("a part of it was not looked at".to_owned())
    }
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
#[derive(Debug)]
struct Job {
    head: Sha,
    /// How its build ended.
    ended: OnceLock<Looked>,
}

impl Job {
    /// Whether it is still the last of `branch` among `jobs`.
    fn is_last(self: &Arc<Self>, branch: &Branch, jobs: &Jobs) -> bool {
        jobs.get(branch).is_some_and(|last| Arc::ptr_eq(last, self))
    }
}

/// Those whose build goes on or waits.
type Jobs = BTreeMap<Branch, Arc<Job>>;

/// The branch whose pushes wait for each other; none where all of the repository's do.
type Turn = (Repo, Option<BranchFolder>);

/// The builds of what is about to be pushed, which go before all else in their repository: one at a time for each branch, and
/// for each repository where its builds do not go side by side.
pub struct PushBuilds {
    /// The daemon's folder.
    state: PathBuf,
    /// The folder of the members' own files.
    members: PathBuf,
    /// The copies that tell which commits stand on a branch of ours, with each commit of main that a push began at; held while
    /// one is asked, since it may be fetched.
    copies: Mutex<Mirrors>,
    /// Tells the open requests: those that are compared with a commit of main, and those whose merge waits.
    reviewed: Arc<dyn Reviewed>,
    compiler: Arc<dyn Compiles>,
    /// Has the duty go on with what gave way.
    news: Arc<IndexNews>,
    jobs: Mutex<Jobs>,
    ended: Condvar,
    /// Held by whoever builds a push there.
    turns: Mutex<BTreeMap<Turn, Arc<Mutex<()>>>>,
    /// The bases of open requests that were tried after a push: one that is still unread is the duty's.
    tried: Mutex<BTreeSet<(Repo, Sha)>>,
}

impl PushBuilds {
    /// Those below `state`, of what stands below `members`, beside the `copies` of the repositories. What was handed over before any
    /// push that still waits goes.
    pub fn of(
        (state, members): (PathBuf, PathBuf),
        copies: Mirrors,
        reviewed: Arc<dyn Reviewed>,
        compiler: Arc<dyn Compiles>,
        news: Arc<IndexNews>,
    ) -> PushBuilds {
        Pointed::let_old_go(&members, PUSHED, (Pushed::LONGEST, Timestamp::now()));
        PushBuilds {
            state,
            members,
            copies: Mutex::new(copies),
            reviewed,
            compiler,
            news,
            jobs: Mutex::default(),
            ended: Condvar::new(),
            turns: Mutex::default(),
            tried: Mutex::default(),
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

    /// The build of `head` that goes on or waits, where that is the last commit of `branch`.
    fn under_way(&self, branch: &Branch, head: &Sha) -> Option<Arc<Job>> {
        let jobs = self.jobs.lock().whole();
        jobs.get(branch).filter(|job| job.head == *head).cloned()
    }

    /// Has `pushed`, which was handed over, be the last commit of its branch, and builds it on a thread of its own.
    fn begin(self: &Arc<Self>, branch: &Branch, pushed: &Pushed) -> io::Result<Arc<Job>> {
        let head = &pushed.change.head;
        let mut jobs = self.jobs.lock().whole();
        // Another push of the commit may have begun it since.
        if let Some(job) = jobs.get(branch).filter(|job| job.head == *head) {
            return Ok(Arc::clone(job));
        }
        let job = Arc::new(Job {
            head: head.clone(),
            ended: OnceLock::new(),
        });
        let (builds, of, what) = (Arc::clone(self), branch.clone(), pushed.clone());
        let named = thread::Builder::new().name("co push's build".to_owned());
        let built = Arc::clone(&job);
        named.spawn(move || builds.build((&of, &built), &what))?;
        jobs.insert(branch.clone(), Arc::clone(&job));
        // Whoever waits for the one before hears that this one took its place.
        drop(jobs);
        self.ended.notify_all();
        Ok(job)
    }

    /// Builds `pushed`, which is `job` of `branch`, once no other push is built that it waits for, and lets go what was handed
    /// over of it. Whoever pushed has the answer before the bases of other requests are read, and the next push after one of
    /// these.
    fn build(&self, (branch, job): (&Branch, &Arc<Job>), pushed: &Pushed) {
        let repo = &pushed.change.repo;
        // Until its index is kept, so that the duty does not build the commit too.
        let wanted = self.news.wants(repo);
        let goes_beside = self.compiler.goes_beside(repo);
        let of = (repo.clone(), goes_beside.then_some(branch.1));
        let turn = Arc::clone(self.turns.lock().whole().entry(of).or_default());
        let turn = turn.lock().whole();
        let built = AssertUnwindSafe(|| self.head((branch, job), pushed));
        let looked = match panic::catch_unwind(built) {
            Ok(Ok(looked)) => looked,
            Ok(Err(error)) => Looked::NotHere(error.to_string()),
            Err(_) => Looked::NotHere("its build panicked".to_owned()),
        };
        let bases = self.untried_bases(repo).unwrap_or_else(|error| {
            tracing::warn!(%repo, %error, "which bases of open requests were not read is not known");
            BTreeSet::new()
        });
        // Where builds go side by side the next push of the branch waits for none of what follows.
        let turn = (!goes_beside).then_some(turn);
        let held = (goes_beside || !bases.is_empty()).then_some((turn, wanted));
        self.let_go(pushed);
        let mut jobs = self.jobs.lock().whole();
        job.ended.get_or_init(|| looked);
        if job.is_last(branch, &jobs) {
            jobs.remove(branch);
        }
        drop(jobs);
        self.ended.notify_all();
        if goes_beside {
            let read = AssertUnwindSafe(|| self.read_merge(repo));
            match panic::catch_unwind(read) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%repo, %error, "the head whose merge waits was not read after a push");
                }
                Err(_) => {
                    tracing::warn!(%repo, "the build of the head whose merge waits panicked");
                }
            }
        }
        let copy = self.copies.lock().whole().of(repo).git_dir().to_owned();
        for (before, base) in bases.iter().enumerate() {
            // Those left are read after that push, or by the duty.
            if before > 0 && self.push_waits(repo) {
                break;
            }
            self.tried
                .lock()
                .whole()
                .insert((repo.clone(), base.clone()));
            let read = || self.read_base(repo, (Place::Main, &copy), base);
            match panic::catch_unwind(AssertUnwindSafe(read)) {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%repo, %base, %error, "the base of an open request was not read");
                }
                Err(_) => {
                    tracing::warn!(%repo, %base, "the build of an open request's base panicked");
                }
            }
        }
        drop(held);
        self.news.point();
    }

    /// Whether a push of `repo` waits for the turn, asked by whoever has it and gave the answer of its own.
    fn push_waits(&self, repo: &Repo) -> bool {
        self.jobs.lock().whole().keys().any(|(of, _)| of == repo)
    }

    /// Those of [`PushBuilds::unread_bases`] that no push tried yet. Of those tried, the ones that were read since are
    /// forgotten.
    fn untried_bases(&self, repo: &Repo) -> Result<BTreeSet<Sha>, ShelfError> {
        let mut bases = self.unread_bases(repo)?;
        let mut tried = self.tried.lock().whole();
        tried.retain(|(of, base)| of != repo || bases.contains(base));
        bases.retain(|base| !tried.contains(&(repo.clone(), base.clone())));
        Ok(bases)
    }

    /// The commits of main that open requests of ours in `repo` are compared with and that are to be read, though the heads of
    /// these requests were.
    fn unread_bases(&self, repo: &Repo) -> Result<BTreeSet<Sha>, ShelfError> {
        let shelf = Shelf::of(&self.state, repo);
        let now = Timestamp::now();
        let mut unread = BTreeSet::new();
        let open = self.reviewed.under_review(repo).unwrap_or_default();
        for request in open.iter().filter(|request| request.ours) {
            let note = shelf.note(&request.head)?;
            let base = note
                .filter(|note| note.has_index())
                .and_then(|note| note.base);
            if let Some(base) = base
                && shelf.is_due(&base, None, now)?
            {
                unread.insert(base);
            }
        }
        Ok(unread)
    }

    /// Reads `base`, a commit of main in `repo` that the repository at `copy` holds, in the folder of `place`, where it is to
    /// be read, and tells whether it needed no build. What may pass is not kept: the next push that begins at it tries it
    /// again.
    fn read_base(
        &self,
        repo: &Repo,
        (place, copy): (Place, &Path),
        base: &Sha,
    ) -> Result<bool, CallersIndexError> {
        let shelf = Shelf::of(&self.state, repo);
        let now = Timestamp::now();
        if !shelf.is_due(base, None, now)? {
            return Ok(true);
        }
        if let Some(nothing) = Readers::nothing_at(copy, base, &System::default()) {
            shelf.keep_none(base, None, NoIndex::Never(nothing))?;
            self.news.kept();
            return Ok(true);
        }
        let read = ToRead::of(base, shelf.read_by());
        let made = self.compiler.index(repo, place, copy, read);
        if let Err(why @ (Unmade::ForNow(_) | Unmade::Stopped)) = &made {
            tracing::warn!(%repo, %base, %why, "a base was not read");
            return Ok(false);
        }
        let built = Built { shelf: &shelf, now };
        built.keep(made, (base, None))?;
        self.news.kept();
        Ok(false)
    }

    /// Lets go what was handed over of `pushed`.
    fn let_go(&self, pushed: &Pushed) {
        if let Err(error) = pushed.handed().let_go(&self.members) {
            tracing::warn!(%error, "what a push handed over stays");
        }
    }

    /// Reads the head of the request in `repo` whose merge waits for that alone, where the copy or GitHub's branches hold it,
    /// or the commit of main where its branch began, where that is still to be read: one build, since a push waits for it.
    fn read_merge(&self, repo: &Repo) -> Result<(), CallersIndexError> {
        let now = Timestamp::now();
        let waiting = Waiting {
            state: &self.state,
            reviewed: &*self.reviewed,
        };
        let Some(request) = waiting.merge(repo, now)? else {
            return Ok(());
        };
        let head = &request.head;
        let shelf = Shelf::of(&self.state, repo);
        let copies = self.copies.lock().whole();
        let copy = copies.of(repo).within(FETCHES);
        if !copy.has(&[head])? {
            copy.fetch_branches()?;
            // One that no branch there holds is the duty's to fetch.
            if !copy.has(&[head])? {
                return Ok(());
            }
        }
        let base = copy.fork(&copy.newest()?, head)?;
        let commits = Commits {
            copy: &copy,
            shelf: &shelf,
        };
        if let Some(why) = commits.spared(head, base.as_ref())? {
            request.keep_spared(&shelf, base.as_ref(), why)?;
            self.news.kept();
            return Ok(());
        }
        let git_dir = copy.git_dir().to_owned();
        drop(copies);
        if let Some(base) = &base
            && !self.read_base(repo, (Place::Main, &git_dir), base)?
        {
            return Ok(());
        }
        if shelf.is_due(head, base.as_ref(), now)? {
            let at = request.place();
            let read = ToRead::of(head, shelf.read_by());
            let made = self.compiler.index(repo, at, &git_dir, read);
            let built = Built { shelf: &shelf, now };
            built.keep(made, (head, base.as_ref()))?;
            self.news.kept();
        }
        Ok(())
    }

    /// Builds the commit of `pushed` in the repository's turn: the copy of its files is made then too, so that those that wait
    /// take no room. The commit of main where its branch began is read before it, since the lints tell what the push adds to
    /// that: in the folder of the branch, as a caller named it. Where it was read already, a head whose merge waits for nothing
    /// else goes in its place, so that no push waits for more than one build beside its own. A newer commit of the branch that
    /// came meanwhile takes its place.
    ///
    /// Where the builds go side by side, that commit of main is read beside the push's own instead, in main's folder. Not where
    /// one of the two has a submodule: this machine may build it then, and the next push stops what is built here for main.
    fn head(
        &self,
        (branch, job): (&Branch, &Arc<Job>),
        pushed: &Pushed,
    ) -> Result<Looked, ClippyError> {
        let Pointed { repo, base, head } = &pushed.change;
        if !job.is_last(branch, &self.jobs.lock().whole()) {
            return Ok(Looked::replaced());
        }
        let copy =
            pushed
                .handed()
                .copied(&self.members, &self.state, &System::default())?;
        if let Some(looked) = self.as_its_base(&pushed.change, &copy.git_dir)? {
            return Ok(looked);
        }
        self.compiler.yields(repo);
        let place = Place::Branch(branch.1);
        let base = (base != head).then_some(base);
        let goes_beside = self.compiler.goes_beside(repo);
        let has_submodule = |commit: &Sha| {
            let (clone, runner) = (&*copy.git_dir, &System::default());
            let files = Files {
                clone,
                commit,
                runner,
            };
            files.has_submodule()
        };
        let reads_both = match base {
            Some(base) if goes_beside => !has_submodule(head)? && !has_submodule(base)?,
            _ => false,
        };
        if !reads_both {
            let is_read = match base {
                Some(base) => self.read_base(repo, (place, &copy.git_dir), base)?,
                None => true,
            };
            // Where they go side by side it is read after the answer.
            if is_read
                && !goes_beside
                && let Err(error) = self.read_merge(repo)
            {
                tracing::warn!(%repo, %error, "the head whose merge waits was not read before a push");
            }
            if !job.is_last(branch, &self.jobs.lock().whole()) {
                return Ok(Looked::replaced());
            }
        }
        // Before the build: its outcome is kept by the features that it reads the code with.
        let shelf = Shelf::of(&self.state, repo);
        let read = ToRead {
            commit: head,
            base,
            by: shelf.read_by(),
        };
        let own = || self.compiler.index(repo, place, &copy.git_dir, read);
        let made = match base.filter(|_| reads_both) {
            // Main holds it, as `ClippyServed::foreign` saw.
            Some(base) => thread::scope(|scope| {
                let of_main = (Place::Main, &*copy.git_dir);
                let base = scope.spawn(move || self.read_base(repo, of_main, base));
                let made = own();
                let base = base.join();
                base.unwrap_or_else(|panicked| panic::resume_unwind(panicked))?;
                Ok::<_, CallersIndexError>(made)
            })?,
            None => own(),
        };
        drop(copy);
        // What may pass is not kept: the head of the request is tried again at once.
        if let Err(why @ (Unmade::ForNow(_) | Unmade::Stopped)) = &made {
            return Ok(Looked::NotHere(why.to_string()));
        }
        let built = Built {
            shelf: &shelf,
            now: Timestamp::now(),
        };
        built.keep(made, (head, base))?;
        self.news.kept();
        Ok(self.kept(&pushed.change)?.unwrap_or_else(Looked::in_part))
    }

    /// Keeps of the head of `change`, whose commits `copy` holds, what is kept of its base, and answers by it, where it changes
    /// no code, no manifest and no lock file: that needs no build, and so no folder of the branch. None where it changes one,
    /// or where the base is still to be read.
    fn as_its_base(
        &self,
        change: &Pointed,
        copy: &Path,
    ) -> Result<Option<Looked>, CallersIndexError> {
        let Pointed { repo, base, head } = change;
        let shelf = Shelf::of(&self.state, repo);
        if base == head || shelf.is_due(base, None, Timestamp::now())? {
            return Ok(None);
        }
        // Where git gives no answer, the build says why.
        let changes = Readers::any_reads(copy, (base, head), true, &System::default());
        if changes.unwrap_or(true) || !shelf.keep_as(head, base)? {
            return Ok(None);
        }
        self.news.kept();
        Ok(Some(self.kept(change)?.unwrap_or_else(Looked::in_part)))
    }
}

/// Answers [`ClippyRoute`].
pub struct ClippyServed {
    /// The settings, which name the repositories whose commits it builds.
    pub build: Build,
    /// Knows each commit that came from there, a stranger's too.
    pub github: Arc<dyn GitHub + Send + Sync>,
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
    /// The index was not kept.
    #[error(transparent)]
    Kept(#[from] CallersIndexError),
    /// GitHub did not tell which commits it holds, or its branches were not fetched.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// Git did not tell what stands in the commit that it begins from.
    #[error(transparent)]
    Files(#[from] RunError),
    /// No thread began for the build.
    #[error("no thread for the build of a push: {0}")]
    Thread(io::Error),
    /// The settings do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
}

impl ClippyServed {
    /// Why `pushed` is not built as our own code; none where it is. What a member has of a stranger's came by GitHub, which
    /// keeps each commit, so one that it knows is ours only where a branch of ours holds it. One that a member made and did
    /// not push is not known there. The main branch holds the base, so nothing below that is left out.
    fn foreign(&self, pushed: &Pushed) -> Result<Option<String>, ClippyError> {
        let Pointed { repo, base, head } = &pushed.change;
        let mut commits = pushed.commits.clone();
        commits.insert(head.clone());
        let known = self.github.known(repo, &commits)?;
        let copies = self.builds.copies.lock().whole();
        let copy = copies.of(repo).within(FETCHES);
        let foreign = || -> Result<Option<String>, GitHubError> {
            Ok(if !copy.main_holds(base)? {
                Some(format!("its base {base} is not on the main branch"))
            } else if !copy.branches_hold(&known)? {
                Some("GitHub knows a commit of it that no branch there holds".to_owned())
            } else {
                None
            })
        };
        if foreign()?.is_none() {
            return Ok(None);
        }
        copy.fetch_branches()?;
        Ok(foreign()?)
    }

    /// Whether the commit of main that `change` begins from has a submodule. The copy holds that one.
    fn has_submodule(&self, change: &Pointed) -> Result<bool, RunError> {
        let copies = self.builds.copies.lock().whole();
        let copy = copies.of(&change.repo);
        let files = Files {
            clone: copy.git_dir(),
            commit: &change.base,
            runner: &System::default(),
        };
        files.has_submodule()
    }

    /// The build of `pushed`, the last commit of `branch`, which begins where none goes on; or the answer where none is needed or
    /// can be.
    fn job(
        &self,
        branch: &Branch,
        pushed: &Pushed,
    ) -> Result<ControlFlow<Looked, Arc<Job>>, ClippyError> {
        let (builds, change) = (&self.builds, &pushed.change);
        let repo = &change.repo;
        let lanes = Lanes::if_there(&self.build)?;
        let lanes = lanes.filter(|lanes| lanes.has_clippy_here(repo));
        let Some(lanes) = lanes else {
            return Ok(ControlFlow::Break(Looked::NotHere(format!(
                "`machine` in lanes.toml names none that reads {repo}, and `clippy` in its row does not say `here`"
            ))));
        };
        if let Some(kept) = builds.kept(change)? {
            return Ok(ControlFlow::Break(kept));
        }
        if let Some(job) = builds.under_way(branch, &change.head) {
            return Ok(ControlFlow::Continue(job));
        }
        if !pushed.handed().waits(&builds.members) {
            return Ok(ControlFlow::Break(Looked::Unknown));
        }
        if let Some(why) = self.foreign(pushed)? {
            return Ok(ControlFlow::Break(Looked::NotHere(why)));
        }
        if !lanes.asks_clippy_here(repo) && self.has_submodule(change)? {
            // The other machine reads none of these, and this one builds it for no push that did not ask.
            let why = "a commit with submodules is read by no other machine".to_owned();
            return Ok(ControlFlow::Break(Looked::NotHere(why)));
        }
        let begun = builds.begin(branch, pushed).map_err(ClippyError::Thread)?;
        Ok(ControlFlow::Continue(begun))
    }
}

impl Serves for ClippyServed {
    type Route = ClippyRoute;
    type Error = ClippyError;

    fn serve(&self, pushed: Pushed) -> Result<Looked, ClippyError> {
        let began = Instant::now();
        let builds = &self.builds;
        let branch = (pushed.change.repo.clone(), BranchFolder::of(&pushed.branch));
        // Only the end of a build lets go of what it was built of.
        let job = match self.job(&branch, &pushed) {
            Ok(ControlFlow::Continue(job)) => job,
            Ok(ControlFlow::Break(looked)) => {
                if looked != Looked::Unknown {
                    builds.let_go(&pushed);
                }
                return Ok(looked);
            }
            Err(error) => {
                builds.let_go(&pushed);
                return Err(error);
            }
        };
        // Each that waits holds a thread of the daemon: one too many is told at once that the build goes on.
        let held = HeldAsk::of(&self.waiting, MOST_WAIT).ok();
        let longest = match held {
            Some(_) => WAITS.saturating_sub(began.elapsed()),
            None => Duration::ZERO,
        };
        let goes_on =
            |jobs: &mut Jobs| job.ended.get().is_none() && job.is_last(&branch, jobs);
        let waited =
            builds
                .ended
                .wait_timeout_while(builds.jobs.lock().whole(), longest, goes_on);
        let (jobs, _) = waited.whole();
        Ok(match job.ended.get() {
            Some(looked) => looked.clone(),
            None if job.is_last(&branch, &jobs) => Looked::UnderWay,
            None => Looked::replaced(),
        })
    }
}
