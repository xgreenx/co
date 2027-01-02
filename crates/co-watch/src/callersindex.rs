//! The index of who calls whom at the newest state of main of each repository in work, which the daemon compiles from its own
//! copy, and that of the head of each open request there, which goes on from main's build.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Condvar,
        Mutex,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Asked,
    Files,
    Index,
    NoIndex,
    ReadBy,
    Readers,
    ReviewedHeads,
    Shelf,
    ShelfError,
    TRIES,
    TraceShelf,
    Why,
};
use co_core::{
    Build,
    Clock,
    ConfigError,
    Refusal,
    Repo,
    Sha,
    System,
    Whole as _,
    attached::Sum,
};
use co_github::{
    GitHub,
    GitHubError,
    Hook,
    Hooks,
    KeptCarry,
    Mirror,
    Mirrors,
};
use co_ledger::Projects;
use co_lints::Origin;
use co_messages::{
    messages::room::Room,
    msg::traffic::{
        Judgements,
        Works,
    },
};
use co_run::{
    Runs,
    RunsError,
    Stays,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};
use thiserror::Error;

use crate::{
    duty::{
        Duty,
        News,
        Tell,
        news::Bell,
    },
    event::GitHubEvent,
    hook::Kind,
    mainnames::MainNames,
    openchanges::{
        HeadNews,
        Here,
        ReviewName,
    },
    pointed::{
        Copied,
        Line,
        Pointed,
        PointedError,
    },
    prs::Hears,
    pushed::BranchFolder,
    standings::OpenRequests,
    state::StateError,
    turns::{
        Head,
        Round,
        Turns,
        UnderWay,
        Waiting,
    },
};

/// How often the main branch of each repository is looked at, and so the least time between two builds of one.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// How long a build waits for the runs of the queue before it goes beside them.
const WAITS: Duration = Duration::from_secs(60 * 60);
/// How long what a command asked for waits until GitHub tells the head of a request of ours that was pushed.
const COMES: Duration = Duration::from_secs(60);
/// How long the newest commit of a repository beside stands without a push: a sample that repairs one nobody told of.
const STANDS: Duration = Duration::from_secs(24 * 60 * 60);

/// A request under review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnderReview {
    /// Which.
    pub name: ReviewName,
    /// Its last commit.
    pub head: Sha,
    /// What it is compared with.
    pub base: ReviewBase,
    /// Whether the company is known to have opened it, from a branch of the repository's own: a stranger who may write opens
    /// one from there too. Of one that no open task links nobody knows it.
    pub ours: bool,
    /// The branch of ours that it goes from; none for a stranger's, and for a change of this computer.
    pub branch: Option<String>,
    /// Its own branch where another request may stand on it: one of ours that goes into the default branch.
    pub below: Option<String>,
    /// Whether it is a draft.
    pub draft: bool,
    /// When we last pushed to it, as far as it is known.
    pub pushed: Option<Timestamp>,
}

/// What a head under review is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewBase {
    /// The newest commit of the branch that the request goes into.
    Branch(String),
    /// The commit that a change was opened from, which its head holds.
    Commit(Sha),
}

impl ReviewBase {
    /// The branch, where it is one.
    pub fn branch(&self) -> Option<&String> {
        match self {
            ReviewBase::Branch(name) => Some(name),
            ReviewBase::Commit(_) => None,
        }
    }

    /// The branch or the commit.
    pub(crate) fn name(&self) -> &str {
        match self {
            ReviewBase::Branch(name) => name,
            ReviewBase::Commit(commit) => commit.as_str(),
        }
    }
}

impl UnderReview {
    /// Keeps on `shelf` why its head, compared with `base`, is not built.
    pub(crate) fn keep_spared(
        &self,
        shelf: &Shelf,
        base: Option<&Sha>,
        why: NoIndex,
    ) -> Result<(), ShelfError> {
        match why.is_untouched() {
            true => shelf.keep_untouched(&self.head, base, self.base.name().to_owned()),
            false => shelf.keep_none(&self.head, None, why),
        }
    }

    /// Whose it is.
    pub(crate) fn origin(&self) -> Origin {
        match self.ours {
            true => Origin::Ours,
            false => Origin::Outside,
        }
    }

    /// The last commits of those among the `open` that the change of another one may stand on, which `is_own` tells: requests of
    /// ours. A ready one was let go by the lints, and a merge of the change would bring what they still ask of a draft, so only
    /// a change that `is_draft` itself leaves that to it.
    pub(crate) fn below(
        open: &[UnderReview],
        is_own: impl Fn(&UnderReview) -> bool,
        is_draft: bool,
    ) -> BTreeSet<Sha> {
        let others = open.iter().filter(|one| {
            one.ours
                && one.name.pull_request().is_some()
                && !is_own(one)
                && (is_draft || !one.draft)
        });
        others.map(|one| one.head.clone()).collect()
    }

    /// The folder that the head of one of ours is built in.
    pub(crate) fn place(&self) -> Place {
        match &self.branch {
            Some(branch) => Place::Branch(BranchFolder::of(branch)),
            None => Place::Request(self.name.number()),
        }
    }

    /// The indexes below `state` that keep that of its head.
    pub(crate) fn shelf(&self, state: &Path) -> Shelf {
        let shelf = Shelf::of(state, self.name.repo());
        match self.ours {
            true => shelf,
            false => shelf.stranger_s(self.name.number()),
        }
    }
}

/// Tells the requests under review.
pub trait Reviewed: Send + Sync {
    /// Each repository that may have one.
    fn repositories(&self) -> BTreeSet<Repo>;

    /// Hears in which repositories of ours at GitHub somebody works, all of them each time: a request there counts, though no
    /// task links it and no project names the repository. Who has a fixed list of requests has no use for it.
    fn work_goes_on_in(&self, _: BTreeSet<Repo>) {}

    /// Each open request of `repo`; none while they are not known.
    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>>;
}

impl Reviewed for OpenRequests {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.told().repositories()
    }

    fn work_goes_on_in(&self, repos: BTreeSet<Repo>) {
        OpenRequests::work_goes_on_in(self, repos);
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        self.open_in(repo)
    }
}

/// Why a compiler made no index, in one sentence.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Unmade {
    /// The commit gives none, whenever it is tried.
    #[error("{0}")]
    ByCommit(String),
    /// Something else stood in the way, which may pass.
    #[error("{0}")]
    ForNow(String),
    /// It was lost for a cause that is not the commit's: one that ends well shows that this is gone.
    #[error("{0}")]
    Lost(String),
    /// Another one wanted its place: [`Compiles::stop`] or [`Compiles::yields`] ended it.
    #[error("it was stopped, and goes on later")]
    Stopped,
}

impl Unmade {
    /// Whether another try may give one.
    pub(crate) fn may_pass(&self) -> bool {
        match self {
            Unmade::ByCommit(_) => false,
            Unmade::ForNow(_) | Unmade::Lost(_) | Unmade::Stopped => true,
        }
    }
}

impl From<Stays> for Unmade {
    fn from(why: Stays) -> Unmade {
        match why {
            Stays::Lost(_) | Stays::Shut(_) => Unmade::Lost(why.to_string()),
            // The commit may be the cause, which a good reading of another says nothing of.
            Stays::Here(_)
            | Stays::Private(_)
            | Stays::Amiss(_)
            | Stays::Unsigned(_)
            | Stays::Cut(_) => Unmade::ForNow(why.to_string()),
        }
    }
}

impl From<Refusal> for Unmade {
    fn from(why: Refusal) -> Unmade {
        Unmade::ForNow(why.to_string())
    }
}

/// The folder that a build goes on in: each holds what the last build there left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// That of the main branch.
    Main,
    /// That of the open request of this number, which begins as a copy of main's.
    Request(u64),
    /// That of a branch of ours, which begins as a copy of main's too: a push builds there before a request is open.
    Branch(BranchFolder),
    /// That of what commands point at, whose code is read as other people's.
    Pointed {
        /// What stands there as the build begins.
        left: Left,
    },
}

/// What stands in the folder of what commands point at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Left {
    /// What the builds of another change left, which goes first.
    ByOthers,
    /// What the build of the same commit left as it was stopped, which goes on there.
    ByItself,
    /// What the build of the other commit of the change left.
    ByItsStart,
}

impl Left {
    /// What the build of the same commit finds once this one was stopped.
    fn stopped(self) -> Left {
        match self {
            Left::ByOthers | Left::ByItself => Left::ByItself,
            Left::ByItsStart => Left::ByItsStart,
        }
    }
}

/// A commit that an index is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToRead<'c> {
    /// It.
    pub commit: &'c Sha,
    /// The commit of the main branch that it changes, where GitHub may not know it yet; none for one that came from there.
    pub base: Option<&'c Sha>,
    /// How it is read.
    pub by: &'c ReadBy,
}

impl<'c> ToRead<'c> {
    /// `commit`, which came from GitHub, to be read as `by` says.
    pub fn of(commit: &'c Sha, by: &'c ReadBy) -> ToRead<'c> {
        ToRead {
            commit,
            base: None,
            by,
        }
    }
}

/// Makes the index of a commit, on this machine or on another one.
pub trait Compiles: Send + Sync {
    /// Whether runs of the queue go on or wait here, behind which a build stands.
    fn is_busy(&self) -> bool;

    /// Whether the builds of several branches of `repo` go on side by side. Else each waits for the one before it.
    fn goes_beside(&self, repo: &Repo) -> bool;

    /// The index of a commit of `repo`, which the repository at `copy` holds, built in the folder of `place`; else why there
    /// is none. Somebody waits for it, so it goes before the build of a version and the runs
    /// of the queue here.
    fn index(
        &self,
        repo: &Repo,
        place: Place,
        copy: &Path,
        read: ToRead<'_>,
    ) -> Result<Index, Unmade>;

    /// What the settings say of the indexes of each of `repos`; nothing where they do not read, and then what they said last
    /// holds on.
    fn settings(&self, repos: &BTreeSet<Repo>) -> BTreeMap<Repo, ReadBy>;

    /// By which a change of the settings is known that say what a commit is read with, whichever machine reads it; none where
    /// they do not read.
    fn settings_sum(&self) -> Option<Sum>;

    /// Whether a build goes on that a daemon before this one began, or it is not known.
    fn builds_for_one_before(&self) -> bool;

    /// Removes the folder that the change of `repo` was built in which a command pointed at.
    fn let_pointed_go(&self, repo: &Repo);

    /// Ends the build of the main branch of `repo`, or of what a command points at there, within a few seconds, with
    /// [`Unmade::Stopped`]: a head of ours waits for the place. Nothing where another goes on.
    fn yields(&self, repo: &Repo);

    /// Removes what the builds left of each repository that `open` does not name, and in the others each folder but main's and
    /// those of the open requests, which it names. That of a branch of ours that had none yet rests a while first. All of a
    /// repository stays whose open requests are not known, which it names with none. Where the disk is short of room, any of
    /// them goes in which nobody builds, those of requests first.
    fn keep_only(&self, open: &BTreeMap<Repo, Option<BTreeSet<Place>>>);

    /// How long the index of a head that a review was given at stays once its request is over, by the settings.
    fn keeps_reviewed(&self) -> SignedDuration;

    /// Removes what the queue's runs compiled for each request of the repositories that `open` names, but for the ones open
    /// there.
    fn keep_runs_of(&self, open: &BTreeMap<Repo, BTreeSet<u64>>);
}

/// The folder that the commits of one change are built in which a command pointed at: what the first build finds there of
/// another change goes, and all of it with this value, but for that of a build which was stopped.
struct PointedFolder<'c> {
    compiler: &'c dyn Compiles,
    repo: &'c Repo,
    left: Left,
    /// Whether a commit of the change was built there and none is to go on.
    is_done: bool,
}

/// What a command points at whose build was stopped for one of ours, and what stands in its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StoppedChange {
    change: Pointed,
    left: Left,
}

/// The builds that made way for one of ours.
#[derive(Debug, Default)]
pub struct MadeWay {
    /// The change of each repository whose build goes on later.
    stopped: BTreeMap<Repo, StoppedChange>,
    /// The head that the last of them made way for, until GitHub tells it of a request.
    awaited: Option<AwaitedHead>,
}

/// A head that was pushed to an open request of ours: the event of a push comes before the look that tells it.
#[derive(Debug)]
struct AwaitedHead {
    repo: Repo,
    head: Sha,
    /// When what a command asked for goes on without it.
    until: Timestamp,
}

impl MadeWay {
    /// What stands in the folder of `change`.
    fn left_of(&self, change: &Pointed) -> Left {
        let stopped = self.stopped.get(&change.repo);
        let stopped = stopped.filter(|stopped| stopped.change == *change);
        stopped.map_or(Left::ByOthers, |stopped| stopped.left)
    }

    /// Whether the head that a build made way for is still to come at `now`, by the open requests that `reviewed` tells.
    fn awaits(&mut self, reviewed: &dyn Reviewed, now: Timestamp) -> bool {
        self.awaited.take_if(|awaited| {
            let open = reviewed.under_review(&awaited.repo).unwrap_or_default();
            awaited.until <= now || open.iter().any(|one| one.head == awaited.head)
        });
        self.awaited.is_some()
    }
}

/// The build of what a command points at, while it goes on.
struct PointedBuild {
    repo: Repo,
    compiler: Arc<dyn Compiles>,
    reviewed: Arc<dyn Reviewed>,
    state: PathBuf,
    /// The head of ours that it was stopped for, with its repository.
    stopped_for: Option<(Repo, Sha)>,
}

impl PointedBuild {
    /// Has it stop where `event`, a push to `branch`, brings the head of an open request of ours that is not built.
    fn makes_way(&mut self, event: &GitHubEvent, branch: &str) {
        let is_ours = |open: Vec<UnderReview>| {
            open.iter()
                .any(|one| one.ours && one.branch.as_deref() == Some(branch))
        };
        let Some(head) = &event.head else { return };
        if !self.reviewed.under_review(&event.repo).is_some_and(is_ours) {
            return;
        }
        let shelf = Shelf::of(&self.state, &event.repo);
        match shelf.is_due(head, None, Timestamp::now()) {
            Ok(false) => {}
            Ok(true) => {
                tracing::info!(repo = %self.repo, %head, "the build that a command asked for is stopped for a head of ours");
                self.stopped_for = Some((event.repo.clone(), head.clone()));
                self.compiler.yields(&self.repo);
            }
            Err(error) => {
                tracing::warn!(repo = %self.repo, %head, %error, "a head of ours waits for the build that a command asked for");
            }
        }
    }
}

impl Drop for PointedFolder<'_> {
    fn drop(&mut self) {
        if self.is_done {
            self.compiler.let_pointed_go(self.repo);
        }
    }
}

/// What tells the duty of a push.
pub struct IndexNews(IndexHeard);

/// Tells each end of a build that a command pointed at.
#[derive(Default)]
struct BuildEnds {
    /// Those that wait and the one that goes on. Held while one ends.
    line: Mutex<Line>,
    ended: Condvar,
}

impl BuildEnds {
    /// Does `build`, one of the daemon's own, and has the line tell of it meanwhile.
    fn during_own<T>(&self, build: impl FnOnce() -> T) -> T {
        self.line.lock().whole().own(true);
        let built = build();
        self.line.lock().whole().own(false);
        built
    }
}

/// Where the duty hears it.
#[derive(Clone)]
pub struct IndexHeard {
    room: Arc<Room>,
    /// How many pushes came since the start.
    count: Arc<AtomicU64>,
    /// The branches pushed to since the last look.
    pushed: Arc<Mutex<BTreeSet<(Repo, String)>>>,
    ends: Arc<BuildEnds>,
    /// What a command asked for that is built now.
    pointed: Arc<Mutex<Option<PointedBuild>>>,
    /// Has the line of finished drafts looked at, where one may wait for a build.
    drafts: Bell,
    /// How many pushes are built or wait for it, by their repository.
    wanted: Arc<Mutex<BTreeMap<Repo, usize>>>,
}

/// A push that is built or waits for it: until this goes, the duty begins nothing in the place of its repository.
pub struct Wanted {
    wanted: Arc<Mutex<BTreeMap<Repo, usize>>>,
    repo: Repo,
}

impl Drop for Wanted {
    fn drop(&mut self) {
        let mut wanted = self.wanted.lock().whole();
        if let Some(pushes) = wanted.get_mut(&self.repo) {
            *pushes -= 1;
            if *pushes == 0 {
                wanted.remove(&self.repo);
            }
        }
    }
}

impl IndexHeard {
    /// Whether a push of `repo` is built or waits for it.
    fn is_wanted(&self, repo: &Repo) -> bool {
        self.wanted.lock().whole().contains_key(repo)
    }

    /// Has the duty look again.
    fn ring(&self) {
        self.count.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

impl IndexNews {
    /// What hears, and what the duty takes from it: both wait in `room`, and ring `drafts` once a build gave its answer.
    pub fn of(room: Arc<Room>, drafts: Bell) -> (IndexNews, IndexHeard) {
        let heard = IndexHeard {
            room,
            drafts,
            count: Arc::default(),
            pushed: Arc::default(),
            ends: Arc::default(),
            pointed: Arc::default(),
            wanted: Arc::default(),
        };
        (IndexNews(heard.clone()), heard)
    }

    /// Keeps the place of `repo` for a push. Once it goes, [`IndexNews::point`] has the duty look at what waited.
    pub fn wants(&self, repo: &Repo) -> Wanted {
        let wanted = Arc::clone(&self.0.wanted);
        *wanted.lock().whole().entry(repo.clone()).or_default() += 1;
        Wanted {
            wanted,
            repo: repo.clone(),
        }
    }

    /// Tells that a commit has its index, or the reason why it gets none.
    pub(crate) fn kept(&self) {
        self.0.drafts.ring();
    }

    /// Has the duty look for what a command handed over.
    pub(crate) fn point(&self) {
        self.0.ring();
    }

    /// Whether what `waits` tells of comes to its end within `longest`: it is asked at each end of a build.
    pub(crate) fn ends_within(
        &self,
        longest: Duration,
        waits: impl Fn() -> bool,
    ) -> bool {
        let BuildEnds { line, ended } = &*self.0.ends;
        let guard = line.lock().whole();
        let waited = ended.wait_timeout_while(guard, longest, |_| waits());
        let (guard, passed) = waited.whole();
        drop(guard);
        !passed.timed_out()
    }

    /// Whether a push of `repo` is built or waits for it.
    pub(crate) fn is_wanted(&self, repo: &Repo) -> bool {
        self.0.is_wanted(repo)
    }

    /// What the daemon builds of what commands pointed at, now and next.
    pub(crate) fn line(&self) -> Line {
        self.0.ends.line.lock().whole().clone()
    }
}

impl Hears for IndexNews {
    fn hear(&self, event: &GitHubEvent) {
        if let (Kind::Push, Some(branch)) = (event.kind, &event.branch) {
            let pushed = (event.repo.clone(), branch.clone());
            self.0.pushed.lock().whole().insert(pushed);
            self.0.ring();
            if let Some(build) = &mut *self.0.pointed.lock().whole() {
                build.makes_way(event, branch);
            }
        }
    }
}

/// The duty: it keeps the index of the newest commit of the main branch, and the traces of each head under review, for
/// each repository in work: one with an open request, and one of our own that somebody lately ran something in or pushed to,
/// or that a member holds a row in. Our own are those on an account of the App, and those that a project or a task names.
pub struct CallersIndex<G> {
    /// Names the main branch of a repository.
    pub github: Arc<G>,
    /// The folder below which the indexes and the traces are kept.
    pub state: PathBuf,
    /// The folder of the members' own files, where commands hand over what they point at.
    pub members: PathBuf,
    /// The copies that tell what a request changes. Whoever opens a review adds its commits to them.
    pub mirrors: Mirrors,
    /// The copies that a name is looked for in, of the newest commit alone. Nobody else fetches into them.
    pub beside: Mirrors,
    /// The repositories whose newest commit came into `beside`, but for those pushed to since.
    pub newest: BTreeMap<Repo, Newest>,
    /// Tells which repositories make a project; a company may have none.
    pub build: Build,
    /// Tells which repositories each task works in, and those of the rows that members hold.
    pub works: Arc<dyn Works>,
    /// Tells the accounts that the App is installed on: a repository there is our own, though nothing names it.
    pub hooks: Hooks,
    /// Tells whose requests are open.
    pub reviewed: Arc<dyn Reviewed>,
    /// The repositories that stand on this computer, of which GitHub is asked nothing.
    pub here: Here,
    /// The queue, whose runs tell where members work.
    pub runs: Runs,
    /// Makes the indexes: one at a time.
    pub compiler: Arc<dyn Compiles>,
    /// What tells of a push.
    pub heard: IndexHeard,
    /// The main branch of each repository, as GitHub told it since the start.
    pub mains: MainNames,
    /// What GitHub's events told: a main branch that none moved is not fetched again.
    pub carry: Arc<KeptCarry>,
    /// The last fetch of the main branch of each.
    pub fetched: BTreeMap<Repo, Fetched>,
    /// When the main branch of each was last looked at.
    pub looked: BTreeMap<Repo, Timestamp>,
    /// Since when the build of each waits for the queue.
    pub waits: BTreeMap<Repo, Timestamp>,
    /// Tells how long a pass goes on.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// The builds that one of ours stopped.
    pub made_way: MadeWay,
}

/// The time in a pass, which may go on for hours.
struct Passing {
    began: Timestamp,
    clock: Arc<dyn Clock + Send + Sync>,
    /// What the clock said then.
    said: Timestamp,
}

impl Passing {
    fn now(&self) -> Timestamp {
        self.began + self.clock.now().duration_since(self.said)
    }
}

/// How a build came to an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// With an answer, which is kept.
    Answered,
    /// By one of ours that came. It goes on later.
    Stopped,
}

/// Makes the indexes of one repository.
struct Builder {
    compiler: Arc<dyn Compiles>,
    repo: Repo,
    copy: PathBuf,
    /// How it reads the code: as the shelf says that keeps the outcome.
    read_by: ReadBy,
}

impl Builder {
    fn index(&self, place: Place, commit: &Sha) -> Result<Index, Unmade> {
        let read = ToRead::of(commit, &self.read_by);
        let made = self.compiler.index(&self.repo, place, &self.copy, read);
        made.inspect_err(|why| {
            tracing::warn!(repo = %self.repo, ?place, %commit, %why, "no index of callers");
        })
    }
}

/// The heads that a pass tried, each with when the cause of a lost reading had last been seen gone as its try began.
type Tried = BTreeMap<Head, Option<Timestamp>>;

/// Where the outcome of a build is kept.
pub(crate) struct Built<'s> {
    pub(crate) shelf: &'s Shelf,
    pub(crate) now: Timestamp,
}

impl Built<'_> {
    fn keep_index(
        &self,
        index: &Index,
        base: Option<&Sha>,
    ) -> Result<(), CallersIndexError> {
        let again = match index.may_grow() {
            true => self.shelf.next_try(index.commit(), self.now)?,
            false => None,
        };
        Ok(self.shelf.keep_until(index, base, again)?)
    }

    /// Keeps what the build of `commit`, compared with `base`, `made`; of one that was stopped nothing. An index that lacks a
    /// part stays where the next try gives none. One that ends well makes those due that were lost.
    pub(crate) fn keep(
        self,
        made: Result<Index, Unmade>,
        (commit, base): (&Sha, Option<&Sha>),
    ) -> Result<Ended, CallersIndexError> {
        let is_lost = match &made {
            Ok(index) => index.is_lost(),
            Err(why) => matches!(why, Unmade::Lost(_)),
        };
        let loss = is_lost.then(|| self.shelf.loss(commit, self.now));
        let loss = loss.transpose()?;
        let again = match &loss {
            Some(loss) => loss.again,
            None => self.shelf.next_try(commit, self.now)?,
        };
        let why = match made {
            Ok(index) => {
                match loss {
                    Some(loss) => self.shelf.keep_part(&index, base, loss)?,
                    None => {
                        self.keep_index(&index, base)?;
                        self.shelf.ended_well()?;
                    }
                }
                return Ok(Ended::Answered);
            }
            Err(Unmade::Stopped) => return Ok(Ended::Stopped),
            Err(Unmade::ByCommit(why)) => NoIndex::Never(Why::Hindered(why)),
            Err(Unmade::ForNow(why) | Unmade::Lost(why)) => match again {
                Some(again) => NoIndex::NotNow { why, again },
                None => NoIndex::Never(Why::Hindered(format!(
                    "{why}; it was tried {TRIES} times"
                ))),
            },
        };
        if let Some(loss) = loss {
            self.shelf.keep_lost((commit, base), why, loss)?;
        } else if !self.shelf.put_off(commit, base, again)? {
            self.shelf.keep_none(commit, base, why)?;
        }
        Ok(Ended::Answered)
    }
}

/// It keeps nothing between passes: what it knows stands beside the indexes. Whatever an older version kept is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "IgnoredAny")]
pub struct KeepsNothing;

impl From<IgnoredAny> for KeepsNothing {
    fn from(_: IgnoredAny) -> KeepsNothing {
        KeepsNothing
    }
}

/// The newest commit of a repository beside one under review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    /// The branch it is of, the repository's main one.
    pub main: String,
    /// When it came.
    pub came: Timestamp,
}

/// The last fetch of a main branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The branch.
    pub main: String,
    /// When it was asked for, by [`KeptCarry::now`].
    pub asked: Duration,
    /// Whether its newest commit has a submodule; none where git did not tell.
    pub has_submodule: Option<bool>,
}

/// The newest commits of the branches that a request is compared with.
struct Ends {
    /// Of the main branch.
    main: Sha,
    /// Of the branch that the request goes into.
    base: Sha,
}

/// The repositories whose code is our own.
pub struct Ours {
    /// The accounts that the App is installed on.
    pub hooks: Hooks,
    /// Those that stand on this computer.
    pub here: Here,
    /// The projects, whose repositories they are too.
    pub projects: Projects,
}

impl Ours {
    /// Whether `repo` is one.
    pub fn holds(&self, repo: &Repo) -> bool {
        self.hooks.telling_of(repo) == Hook::App
            || self.here.place(repo).is_some()
            || self.projects.of_repo(repo).next().is_some()
    }
}

/// The repositories that are our own, or that a task names, which may be anybody's.
struct Named {
    ours: Ours,
    of_tasks: BTreeSet<Repo>,
}

impl Named {
    fn holds(&self, repo: &Repo) -> bool {
        self.ours.holds(repo) || self.of_tasks.contains(repo)
    }
}

/// The heads that reviews were given at.
struct Judged {
    /// Those of each request of a repository.
    of: BTreeMap<Repo, BTreeMap<u64, Judgements>>,
    /// The index of one stays whose request is open, or was judged or ended after this.
    over: Timestamp,
}

impl Judged {
    /// Those in `repo` whose index stays, where the requests of these numbers are `open`.
    fn staying(&self, repo: &Repo, open: &BTreeSet<u64>) -> ReviewedHeads {
        let judged = self.of.get(repo).into_iter().flatten();
        let stay = judged.filter(|(number, one)| {
            open.contains(number) || Timestamp::from(one.last) > self.over
        });
        stay.map(|(number, one)| (*number, one.heads.clone()))
            .collect()
    }
}

/// The indexes of one repository.
struct Watched<'d, G> {
    duty: &'d CallersIndex<G>,
    repo: &'d Repo,
}

/// Why no index came.
#[derive(Debug, Error)]
pub enum CallersIndexError {
    /// GitHub did not name the main branch or let the commits be fetched.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The order of the builds was not read or kept.
    #[error(transparent)]
    Turns(#[from] StateError),
    /// The projects do not read.
    #[error(transparent)]
    Projects(#[from] ConfigError),
    /// The tasks do not tell which repositories they work in.
    #[error(transparent)]
    Tasks(#[from] Refusal),
    /// The next pass fetches again.
    #[error("the copy holds no {1} yet, the head of {0}")]
    NoHead(ReviewName, Sha),
    /// What a command pointed at did not come over.
    #[error(transparent)]
    Pointed(#[from] PointedError),
    /// The queue did not tell where members work.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// The index was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
}

impl<G: GitHub + Send + Sync + 'static> Duty for CallersIndex<G> {
    const NAME: &'static str = "callers-index";
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    /// Pushes come close together, and the first tells of all. Whoever points at a change waits as long at most.
    const REST: Duration = Duration::from_secs(5);
    type Told = KeepsNothing;
    type Error = CallersIndexError;

    /// The moment the place is free that one of ours waits for: no event tells of it.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let awaited = self.made_way.awaited.as_ref().map(|awaited| awaited.until);
        // A pass that failed before it looked leaves one that is over.
        awaited.filter(|until| *until > now)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let IndexHeard { room, count, .. } = &self.heard;
        let open = (Arc::clone(&self.reviewed), self.here.clone());
        Ok(Some(Box::new(HeadNews::of(room, Arc::clone(count), open))))
    }

    /// The heads of our requests go first, whichever the repository, then the main branches. A main branch that was never read
    /// goes before the heads that are only built again, as each is for a new version. One repository that fails keeps none of
    /// the others back.
    fn pass(
        &mut self,
        _told: &mut KeepsNothing,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CallersIndexError> {
        Copied::let_old_go(&self.state, &*self.compiler);
        let named = self.named()?;
        let mut turns = Turns::of(&self.state)?;
        let pushed = mem::take(&mut *self.heard.pushed.lock().whole());
        let mut kept = self.note_work(&mut turns, &pushed, now);
        let ours = turns
            .lines
            .worked
            .repositories()
            .filter(|repo| named.ours.holds(repo) && self.here.place(repo).is_none());
        self.reviewed.work_goes_on_in(ours.cloned().collect());
        let repos = self.in_work(&turns, &named);
        kept = kept.and(self.fetch_beside(&named.ours.projects, &pushed, now));
        kept = kept.and(self.keep_settings(&repos));
        let judged = self.judged(now);
        for repo in &repos {
            if self.mains.last(repo).is_none() {
                kept = kept.and(self.main_of(repo, now).map(drop));
            }
            // Without them nobody knows which index may go.
            if let Ok(judged) = &judged {
                kept = kept.and(self.watched(repo).forget(judged));
            }
            kept = kept.and(self.watched(repo).trace());
        }
        kept = kept.and(judged.map(drop));
        let mut tried = Tried::new();
        let first = Round::First;
        let time = Passing {
            began: now,
            said: self.clock.now(),
            clock: Arc::clone(&self.clock),
        };
        kept = kept.and(self.build_ours((&mut turns, &mut tried), first, &named, &time));
        kept = kept.and(self.build_pointed((&mut turns, &mut tried), &named, &time));
        // After a start the open requests are known only now, and with them the repositories in work.
        let followed = self.in_work(&turns, &named);
        kept = kept.and(self.keep_settings(&followed));
        let mut followed: Vec<_> = followed.into_iter().collect();
        if !followed.is_empty() {
            turns.lines.cut_mains.keep_only(&followed);
        }
        // Where nobody works, nobody waits.
        followed.sort_by_cached_key(|repo| {
            let cut = turns.lines.cut_mains.place(repo);
            let last = self.last_push(repo).max(turns.lines.worked.last(repo));
            (cut, Reverse(last))
        });
        for repo in &followed {
            match self.goes_first(repo, &turns) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    kept = kept.and(Err(error));
                    continue;
                }
            }
            // One that came meanwhile waits for no main branch.
            kept =
                kept.and(self.build_ours((&mut turns, &mut tried), first, &named, &time));
            kept = kept.and(self.build_pointed((&mut turns, &mut tried), &named, &time));
            kept = kept.and(self.keep(repo, &mut turns, now));
        }
        let all = Round::All;
        kept = kept.and(self.build_ours((&mut turns, &mut tried), all, &named, &time));
        kept = kept.and(self.build_pointed((&mut turns, &mut tried), &named, &time));
        for repo in followed {
            kept = kept.and(self.keep(&repo, &mut turns, now));
            // One that came meanwhile waits for no other main branch.
            kept =
                kept.and(self.build_ours((&mut turns, &mut tried), all, &named, &time));
            kept = kept.and(self.build_pointed((&mut turns, &mut tried), &named, &time));
        }
        kept.and(turns.save().map_err(CallersIndexError::from))
            .map(|()| Vec::new())
    }
}

impl<G: GitHub> CallersIndex<G> {
    /// Keeps in `turns` that somebody worked in each repository of `pushed`, in each that a run was added for, and in each of a
    /// row that a member holds.
    fn note_work(
        &self,
        turns: &mut Turns,
        pushed: &BTreeSet<(Repo, String)>,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let worked = &mut turns.lines.worked;
        for (repo, _) in pushed {
            worked.note(repo.clone(), now);
        }
        let held = self.works.held();
        for repo in held.iter().flatten() {
            worked.note(repo.clone(), now);
        }
        let read = worked.note_runs(&self.runs, now);
        worked.let_go(now);
        turns.save()?;
        held?;
        Ok(read?)
    }

    /// What was judged, and since when a request that is over keeps none of its indexes at `now`.
    fn judged(&self, now: Timestamp) -> Result<Judged, CallersIndexError> {
        Ok(Judged {
            of: self.works.judged()?,
            over: now - self.compiler.keeps_reviewed(),
        })
    }

    fn named(&self) -> Result<Named, CallersIndexError> {
        let of_tasks = self.works.repos()?.into_values().flatten();
        Ok(Named {
            ours: Ours {
                hooks: self.hooks.clone(),
                here: self.here.clone(),
                projects: Projects::if_there(&self.build)?.unwrap_or_default(),
            },
            of_tasks: of_tasks.collect(),
        })
    }

    /// Keeps what the settings say now of the indexes of each of `repos`, for the builds that follow. No other machine reads a
    /// repository with submodules.
    fn keep_settings(&self, repos: &BTreeSet<Repo>) -> Result<(), CallersIndexError> {
        let sum = self.compiler.settings_sum();
        for (repo, mut read_by) in self.compiler.settings(repos) {
            let shelf = Shelf::of(&self.state, &repo);
            if read_by.target.is_some() {
                let last = self.fetched.get(&repo);
                match last.and_then(|last| last.has_submodule) {
                    Some(true) => read_by.target = None,
                    Some(false) => {}
                    // The first fetch after a start tells.
                    None if shelf.is_new()? => {}
                    None => read_by.target.clone_from(&shelf.read_by().target),
                }
            }
            shelf.keep_settings(&read_by)?;
            if let Some(sum) = &sum {
                shelf.settings_are(sum)?;
            }
        }
        Ok(())
    }

    /// The repositories in work: those with an open request, and those of `named` that `turns` say somebody works in, once the
    /// open requests there are known.
    fn in_work(&self, turns: &Turns, named: &Named) -> BTreeSet<Repo> {
        let mut repos = self.reviewed.repositories();
        let worked = CallersIndex::<G>::worked_in(turns, named)
            .filter(|repo| self.reviewed.under_review(repo).is_some());
        repos.extend(worked.cloned());
        repos
    }

    /// Those of `named` that `turns` say somebody works in.
    fn worked_in<'t>(
        turns: &'t Turns,
        named: &'t Named,
    ) -> impl Iterator<Item = &'t Repo> {
        let worked = turns.lines.worked.repositories();
        worked.filter(|repo| named.holds(repo))
    }

    /// Has what the builds left go of each repository out of work, and of each request that is not open any more.
    fn let_ended_go(&self, turns: &Turns, named: &Named) {
        let mut repos = self.reviewed.repositories();
        repos.extend(CallersIndex::<G>::worked_in(turns, named).cloned());
        let mut numbers = BTreeMap::new();
        let mut open: BTreeMap<_, Option<BTreeSet<Place>>> = repos
            .into_iter()
            .map(|repo| {
                let requests = self.reviewed.under_review(&repo);
                if let Some(open) = &requests {
                    // A place of ours is its branch's and names no request.
                    let open = open.iter().filter_map(|one| one.name.pull_request());
                    let open = open.map(|request| request.number).collect();
                    numbers.insert(repo.clone(), open);
                }
                let places = requests.map(|open| {
                    let ours = open.iter().filter(|one| one.ours);
                    ours.map(UnderReview::place).collect()
                });
                (repo, places)
            })
            .collect();
        self.compiler.keep_runs_of(&numbers);
        // After a start the requests of none are known, and so neither is which repository is out of work.
        if open.values().any(Option::is_some) {
            for (repo, StoppedChange { left, .. }) in &self.made_way.stopped {
                let places = open.entry(repo.clone());
                if let Some(places) = places.or_insert_with(|| Some(BTreeSet::new())) {
                    places.insert(Place::Pointed { left: *left });
                }
            }
            self.compiler.keep_only(&open);
        }
    }

    /// When we last pushed to an open request of `repo`.
    fn last_push(&self, repo: &Repo) -> Option<Timestamp> {
        let requests = self.reviewed.under_review(repo)?;
        requests.iter().filter_map(|request| request.pushed).max()
    }

    /// Brings the newest commit of each repository beside one under review where it never came, `pushed` names its main
    /// branch, or it is older than [`STANDS`] at `now`. One that does not come is asked for at the next pass too, and keeps
    /// none of the others back.
    fn fetch_beside(
        &mut self,
        projects: &Projects,
        pushed: &BTreeSet<(Repo, String)>,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let moved =
            |repo: &Repo, main: &str| pushed.contains(&(repo.clone(), main.to_owned()));
        self.newest.retain(|repo, newest| {
            newest.came + STANDS > now && !moved(repo, &newest.main)
        });
        let reviewed = self.reviewed.repositories();
        let beside: BTreeSet<Repo> = reviewed
            .iter()
            .flat_map(|repo| projects.beside(repo))
            .collect();
        let mut fetched = Ok(());
        for repo in beside {
            if self.newest.contains_key(&repo) {
                continue;
            }
            match self.newest(&repo, now) {
                Ok(newest) => drop(self.newest.insert(repo, newest)),
                Err(error) => fetched = fetched.and(Err(error)),
            }
        }
        fetched
    }

    fn newest(&self, repo: &Repo, now: Timestamp) -> Result<Newest, CallersIndexError> {
        let main = self.named_main(repo)?;
        self.beside.of(repo).fetch_newest()?;
        Ok(Newest { main, came: now })
    }

    /// The name of the main branch of `repo`, by the settings where it stands on this computer, else by GitHub.
    fn named_main(&self, repo: &Repo) -> Result<String, CallersIndexError> {
        match self.here.place(repo) {
            Some(place) => Ok(place.main.clone()),
            None => Ok(self.github.repo_default_branch(repo)?),
        }
    }

    /// The same as GitHub told it of late: what it named is kept.
    fn main_of(
        &mut self,
        repo: &Repo,
        now: Timestamp,
    ) -> Result<String, CallersIndexError> {
        if let Some(place) = self.here.place(repo) {
            self.mains.keep(repo.clone(), place.main.clone(), now);
            return Ok(place.main.clone());
        }
        Ok(self.mains.of(repo, &*self.github, now)?)
    }

    /// Who waits for the index of a head.
    fn waiting(&self) -> Waiting<'_> {
        Waiting {
            state: &self.state,
            reviewed: &*self.reviewed,
        }
    }

    /// Whether the main branch of `repo` goes before the heads that are only built again: this program did not read it, and no
    /// build of it ended the daemon.
    fn goes_first(&self, repo: &Repo, turns: &Turns) -> Result<bool, CallersIndexError> {
        Ok(turns.lines.cut_mains.place(repo).is_none()
            && self.watched(repo).main_is_unread()?)
    }

    /// Builds the head of each open request of ours that is due in `round` and not among `tried`, in the order that [`Waiting::ours`]
    /// gives before each build: one that comes while another is built has its turn too, and so has one that was lost and whose
    /// cause was seen gone since its try began. What no build needs any more goes before each as well, since in a busy hour one
    /// always comes.
    fn build_ours(
        &mut self,
        (turns, tried): (&mut Turns, &mut Tried),
        round: Round,
        named: &Named,
        time: &Passing,
    ) -> Result<(), CallersIndexError> {
        let mut kept = Ok(());
        loop {
            self.let_ended_go(turns, named);
            let now = time.now();
            let mut due = self.waiting().ours(&turns.lines, now)?;
            kept = kept.and(mem::replace(&mut due.read, Ok(())));
            // After a start the requests are known only once the pass goes on.
            for one in &due.requests {
                let repo = one.name.repo();
                if self.mains.last(repo).is_none() {
                    kept = kept.and(self.main_of(repo, now).map(drop));
                }
            }
            if due.known {
                let waiting: Vec<_> = due.requests.iter().map(Head::of).collect();
                turns.lines.keep_only(&waiting);
            }
            let waits = |one: &&UnderReview| {
                self.mains.last(one.name.repo()).is_some()
                    && tried.get(&Head::of(one)).is_none_or(|mended| {
                        self.watched(one.name.repo()).is_freed(one, *mended)
                    })
            };
            let left: Vec<_> = due.of(round).iter().filter(waits).collect();
            // The end of the push's build brings the next look.
            let mut free = left
                .iter()
                .filter(|one| !self.heard.is_wanted(one.name.repo()));
            let Some(next) = free.next() else {
                return kept.and(turns.save().map_err(CallersIndexError::from));
            };
            let (repo, head) = (next.name.repo(), Head::of(next));
            let tells_time = turns.lines.tells_time(&head);
            turns.lines.under_way = Some(UnderWay {
                repo: repo.clone(),
                head: Some(head.clone()),
            });
            kept = kept.and(turns.save().map_err(CallersIndexError::from));
            let watched = self.watched(repo);
            let mended = watched.shelf().conditions()?.mended;
            let began = Instant::now();
            let build = || watched.build_request(next, now);
            let built = self.heard.ends.during_own(build);
            if !matches!(built, Ok(Ended::Stopped)) {
                tried.insert(head, mended);
                self.heard.drafts.ring();
            }
            kept = kept.and(built.map(drop));
            let took = SignedDuration::try_from(began.elapsed());
            turns.lines.under_way = None;
            // One that fails ends early, and says nothing of the next.
            if tells_time
                && let (Ok(true), Ok(took)) = (watched.shelf().holds(&next.head), took)
            {
                turns.lines.took.insert(repo.clone(), took);
            }
            kept = kept.and(turns.save().map_err(CallersIndexError::from));
            kept = kept.and(watched.trace());
        }
    }

    /// Keeps the index of the newest commit of `repo` where it is due.
    fn keep(
        &mut self,
        repo: &Repo,
        turns: &mut Turns,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        if self.looked.get(repo).is_some_and(|at| *at + EVERY > now)
            || self.heard.is_wanted(repo)
        {
            return Ok(());
        }
        let own = UnderWay {
            repo: repo.clone(),
            head: None,
        };
        let is_first = turns.lines.cut_mains.place(repo).is_none()
            && self.watched(repo).shelf().is_new()?;
        let main = self.main_of(repo, now)?;
        let newest = match self.stood(repo, &main) {
            Some(newest) => newest,
            None => {
                // A push while it is fetched may come too late for it.
                let asked = self.carry.now();
                let newest = self.watched(repo).fetch(&main).inspect_err(|_| {
                    // It may have another name by now: the next look asks.
                    self.mains.forget(repo);
                })?;
                let has_submodule = self.watched(repo).has_submodule(&newest);
                let fetched = Fetched {
                    main,
                    asked,
                    has_submodule,
                };
                self.fetched.insert(repo.clone(), fetched);
                newest
            }
        };
        let Some(newest) = self.watched(repo).due(newest, now)? else {
            self.looked.insert(repo.clone(), now);
            self.waits.remove(repo);
            return Ok(());
        };
        let since = *self.waits.entry(repo.clone()).or_insert(now);
        // Another machine builds beside this one's runs.
        let builds_here = self.watched(repo).shelf().read_by().target.is_none();
        // The wait begins anew with each start of the daemon, and a first index comes once.
        if !is_first && builds_here && self.compiler.is_busy() && since + WAITS > now {
            return Ok(());
        }
        self.waits.remove(repo);
        self.looked.insert(repo.clone(), now);
        turns.lines.under_way = Some(own);
        let saved = turns.save().map_err(CallersIndexError::from);
        let at = Place::Main;
        let watched = self.watched(repo);
        let build = || watched.build(at, &watched.shelf(), (&newest, None), now);
        let built = self.heard.ends.during_own(build);
        turns.lines.under_way = None;
        turns.lines.cut_mains.ends(repo);
        if matches!(built, Ok(Ended::Stopped)) {
            // It goes on once the push that wanted the place is built.
            self.looked.remove(repo);
        } else {
            self.heard.drafts.ring();
        }
        saved
            .and(built.map(drop))
            .and(turns.save().map_err(CallersIndexError::from))
    }

    /// Builds each change that a command handed over: whoever typed it waits, so no run of the queue goes first. A request of
    /// ours that came meanwhile waits for none of them. One that was stopped goes on before the others of its repository, once
    /// no push is built there. Where it made way for a head of ours, each waits until that is known. One that fails keeps none
    /// of the others back.
    fn build_pointed(
        &mut self,
        (turns, tried): (&mut Turns, &mut Tried),
        named: &Named,
        time: &Passing,
    ) -> Result<(), CallersIndexError> {
        let mut kept = Ok(());
        let ends = Arc::clone(&self.heard.ends);
        *ends.line.lock().whole() = Line::of(Pointed::all(&self.members, time.now()));
        loop {
            let now = time.now();
            let is_done = ends.line.lock().whole().is_empty();
            if is_done {
                return kept;
            }
            if self.made_way.awaits(&*self.reviewed, now) {
                ends.line.lock().whole().own(true);
                return kept;
            }
            kept = kept.and(self.build_ours(
                (&mut *turns, &mut *tried),
                Round::First,
                named,
                time,
            ));
            let is_free = |one: &Pointed| !self.heard.is_wanted(&one.repo);
            let begun = ends.line.lock().whole().begin(is_free);
            let Some(pointed) = begun else {
                return kept;
            };
            let built = self.build_one_pointed(&pointed, time);
            if matches!(built, Ok(Ended::Stopped)) {
                ends.line.lock().whole().stop();
                continue;
            }
            let built = built.map(drop).or_else(|error| {
                let (repo, head) = (&pointed.repo, &pointed.head);
                tracing::warn!(%repo, %head, %error, "a change that a command pointed at was not built");
                let why = NoIndex::NotNow {
                    why: error.to_string(),
                    // The next that is handed over of the same commit may read.
                    again: now,
                };
                let shelf = Shelf::of(&self.state, repo).pointed();
                // It may have come over before, from another commit.
                match shelf.holds(head)? {
                    true => Ok(()),
                    false => shelf.keep_none(head, None, why),
                }
            });
            let mut line = ends.line.lock().whole();
            let gone = pointed.let_go(&self.members);
            line.end();
            drop(line);
            ends.ended.notify_all();
            kept = kept.and(built.map_err(Into::into));
            kept = kept.and(gone.map_err(Into::into));
        }
    }

    fn build_one_pointed(
        &mut self,
        pointed: &Pointed,
        time: &Passing,
    ) -> Result<Ended, CallersIndexError> {
        let now = time.now();
        let git = System::default();
        let left = self.made_way.left_of(pointed);
        self.made_way.stopped.remove(&pointed.repo);
        let copied = pointed.copied(&self.members, &self.state, &git)?;
        // Nobody may work in its repository.
        self.keep_settings(&[pointed.repo.clone()].into())?;
        let own = Shelf::of(&self.state, &pointed.repo);
        let shelf = own.pointed();
        let compiler = Arc::clone(&self.compiler);
        let mut folder = PointedFolder {
            compiler: &*compiler,
            repo: &pointed.repo,
            left,
            is_done: left != Left::ByOthers,
        };
        for commit in shelf.due((&pointed.base, &pointed.head), now)? {
            if let Some(nothing) = Readers::nothing_at(&copied.git_dir, commit, &git) {
                shelf.keep_none(commit, None, NoIndex::Never(nothing))?;
                continue;
            }
            if shelf.takes(&own, commit, now)? {
                continue;
            }
            let builder = Builder {
                compiler: Arc::clone(&self.compiler),
                repo: pointed.repo.clone(),
                copy: copied.git_dir.clone(),
                read_by: shelf.read_by().clone(),
            };
            *self.heard.pointed.lock().whole() = Some(PointedBuild {
                repo: pointed.repo.clone(),
                compiler: Arc::clone(&self.compiler),
                reviewed: Arc::clone(&self.reviewed),
                state: self.state.clone(),
                stopped_for: None,
            });
            folder.is_done = true;
            let place = Place::Pointed { left: folder.left };
            let made = builder.index(place, commit);
            let build = self.heard.pointed.lock().whole().take();
            if made == Err(Unmade::Stopped) {
                folder.is_done = false;
                let stopped = StoppedChange {
                    change: pointed.clone(),
                    left: folder.left.stopped(),
                };
                self.made_way.stopped.insert(pointed.repo.clone(), stopped);
                let stopped_for = build.and_then(|build| build.stopped_for);
                self.made_way.awaited = stopped_for.map(|(repo, head)| AwaitedHead {
                    repo,
                    head,
                    until: time.now() + COMES,
                });
                return Ok(Ended::Stopped);
            }
            folder.left = Left::ByItsStart;
            // Others may ask for the same commit from another base: its note names none.
            Built { shelf: &shelf, now }.keep(made, (commit, None))?;
        }
        shelf.keep_only(&BTreeSet::new(), &BTreeMap::new())?;
        Ok(Ended::Answered)
    }

    /// The newest commit of the branch `main` of `repo` in its copy, where no push moved the branch since it was fetched; none
    /// where it is to be fetched, as where the copy let it go.
    fn stood(&self, repo: &Repo, main: &str) -> Option<Sha> {
        let last = self.fetched.get(repo).filter(|last| last.main == main)?;
        self.carry
            .stands(repo, main, last.asked)
            .then(|| self.watched(repo).copy().base(main).ok())?
    }

    fn watched<'d>(&'d self, repo: &'d Repo) -> Watched<'d, G> {
        Watched { duty: self, repo }
    }
}

/// The commits that `copy` holds, whose indexes are on `shelf`.
pub(crate) struct Commits<'c> {
    pub(crate) copy: &'c Mirror<'c>,
    pub(crate) shelf: &'c Shelf,
}

impl Commits<'_> {
    /// Why nothing can be read at `commit`; none where something can.
    fn nothing(&self, commit: &Sha) -> Option<NoIndex> {
        Readers::nothing_at(self.copy.git_dir(), commit, &System::default())
            .map(NoIndex::Never)
    }

    /// Whether code differs between the two. Where git gives no answer it may, and the build says why.
    fn differ(&self, (from, to): (&Sha, &Sha)) -> Result<bool, CallersIndexError> {
        let asked = Asked {
            clone: self.copy.git_dir(),
            base: from.clone(),
            head: to.clone(),
        };
        let touches = self.shelf.touches_code(&asked, &System::default())?;
        Ok(touches.unwrap_or(true))
    }

    /// Why the head of a request, compared with `base`, is not built: there is nothing to read, or the request changes nothing
    /// of it. None where it is built.
    pub(crate) fn spared(
        &self,
        head: &Sha,
        base: Option<&Sha>,
    ) -> Result<Option<NoIndex>, CallersIndexError> {
        if let Some(nothing) = self.nothing(head) {
            return Ok(Some(nothing));
        }
        let Some(base) = base else {
            return Ok(None);
        };
        let changes = self.differ((base, head))?;
        Ok((!changes).then_some(NoIndex::Never(Why::Untouched)))
    }
}

impl<G: GitHub> Watched<'_, G> {
    fn shelf(&self) -> Shelf {
        Shelf::of(&self.duty.state, self.repo)
    }

    /// The copy that tells what a request of the repository changes. The head of each open one stays in it: its reviewer reads
    /// there. While the open ones are not known, all that it holds stays.
    fn copy(&self) -> Mirror<'_> {
        let copy = self.duty.mirrors.of(self.repo);
        match self.duty.reviewed.under_review(self.repo) {
            Some(open) => copy.keeping(open.into_iter().map(|one| one.head)),
            None => copy.keeping_all(),
        }
    }

    /// Brings the newest of `bases` and the heads of `requests` into `copy`, and lets the others go: a request's by its
    /// number, and a change's by the commit that its author opened. Answers the bases that are gone.
    fn bring(
        copy: &Mirror<'_>,
        bases: &BTreeSet<String>,
        requests: &[&UnderReview],
    ) -> Result<BTreeSet<String>, CallersIndexError> {
        let numbers = requests.iter().filter_map(|one| one.name.pull_request());
        let gone = copy.fetch(bases, &numbers.map(|pr| pr.number).collect())?;
        let changes = requests
            .iter()
            .filter(|one| one.name.pull_request().is_none());
        let commits: Vec<&Sha> = changes.map(|one| &one.head).collect();
        if !commits.is_empty() {
            copy.hold(&commits)?;
        }
        Ok(gone)
    }

    /// Whether the head of `request`, one of ours, or the commit that it is compared with was lost, and the cause was seen gone
    /// since it was `mended` last.
    fn is_freed(&self, request: &UnderReview, mended: Option<Timestamp>) -> bool {
        let shelf = self.shelf();
        let freed = shelf.conditions().and_then(|conditions| {
            Ok(conditions.mended != mended && shelf.is_freed(&request.head)?)
        });
        freed.unwrap_or_else(|error| {
            tracing::warn!(repo = %self.repo, %error, "a lost head waits for the next pass");
            false
        })
    }

    /// Fetches the branch `main` alone: its newest commit.
    fn fetch(&self, main: &str) -> Result<Sha, CallersIndexError> {
        let copy = self.copy();
        copy.fetch(&[main.to_owned()].into(), &BTreeSet::new())?;
        Ok(copy.base(main)?)
    }

    /// Whether `commit` has a submodule; none where git does not tell.
    fn has_submodule(&self, commit: &Sha) -> Option<bool> {
        let copy = self.copy();
        let files = Files {
            clone: copy.git_dir(),
            commit,
            runner: &System::default(),
        };
        files.has_submodule().ok()
    }

    /// Whether this program has no index of the main branch, nor of a commit before its newest one, and never said why.
    fn main_is_unread(&self) -> Result<bool, CallersIndexError> {
        let shelf = self.shelf();
        if shelf.is_new()? {
            return Ok(true);
        }
        let Some(newest) = shelf.main()? else {
            return Ok(false);
        };
        if shelf.note(&newest)?.is_some() {
            return Ok(false);
        }
        let copy = self.copy();
        let last = shelf.last_indexed(copy.git_dir(), &newest, &System::default())?;
        Ok(last.is_none())
    }

    /// `newest`, that of the main branch, where it is to be read. Where nothing can be read there, that is kept, and no build
    /// is due. None is either where no code changed since the last index: the first request with code that is compared with it
    /// has it built.
    fn due(&self, newest: Sha, now: Timestamp) -> Result<Option<Sha>, CallersIndexError> {
        let copy = self.copy();
        let shelf = self.shelf();
        shelf.keep_main(&newest)?;
        if !shelf.is_due(&newest, None, now)? {
            return Ok(None);
        }
        let commits = Commits {
            copy: &copy,
            shelf: &shelf,
        };
        if let Some(nothing) = commits.nothing(&newest) {
            shelf.keep_none(&newest, None, nothing)?;
            return Ok(None);
        }
        let git = System::default();
        let last = shelf.last_indexed(copy.git_dir(), &newest, &git)?;
        let is_told = match last {
            // One that lacks a part serves until its next try.
            Some(last) => {
                !shelf.is_due(&last, None, now)? && !commits.differ((&last, &newest))?
            }
            None => false,
        };
        Ok((!is_told).then_some(newest))
    }

    /// Makes the index of `commit` in the folder of `place` and keeps it on `shelf`, or why there is none; `base` is the commit
    /// that it is compared with.
    fn build(
        &self,
        place: Place,
        shelf: &Shelf,
        (commit, base): (&Sha, Option<&Sha>),
        now: Timestamp,
    ) -> Result<Ended, CallersIndexError> {
        let made = self.builder(shelf).index(place, commit);
        Built { shelf, now }.keep(made, (commit, base))
    }

    /// What builds for `shelf`.
    fn builder(&self, shelf: &Shelf) -> Builder {
        Builder {
            compiler: Arc::clone(&self.duty.compiler),
            repo: self.repo.clone(),
            copy: Mirrors::git_dir(&self.duty.mirrors.folder, self.repo),
            read_by: shelf.read_by().clone(),
        }
    }

    /// Lets go what is kept of the heads that no open request has any more, but for those of `judged` that stay.
    fn forget(&self, judged: &Judged) -> Result<(), CallersIndexError> {
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        let (ours, strangers): (Vec<_>, Vec<_>) =
            requests.iter().partition(|request| request.ours);
        let open = requests.iter().map(|one| one.name.number()).collect();
        let ours = ours.iter().map(|one| one.head.clone()).collect();
        let strangers = strangers
            .iter()
            .map(|one| (one.name.number(), one.head.clone()))
            .collect();
        let reviewed = judged.staying(self.repo, &open);
        self.shelf()
            .keep_with_reviewed((&ours, &strangers), &reviewed)?;
        Ok(())
    }

    /// Reads the head of `request`, one of ours, and before it the commit of main where its branch began: what the head
    /// brings is told by the two. The author waits for it, so no run of the queue goes first. Where a push stops the first of
    /// them, the head waits too: the push wants the place.
    fn build_request(
        &self,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<Ended, CallersIndexError> {
        let copy = self.copy();
        match self.fetched(&copy, request)? {
            Some(ends) => self.build_head((&copy, &ends), request, now),
            None => Ok(Ended::Answered),
        }
    }

    /// Brings into `copy` the commits of `request` and the newest of the main branch; none until that has a name.
    fn fetched(
        &self,
        copy: &Mirror<'_>,
        request: &UnderReview,
    ) -> Result<Option<Ends>, CallersIndexError> {
        let Some(main) = self.duty.mains.last(self.repo) else {
            return Ok(None);
        };
        let bases = request
            .base
            .branch()
            .into_iter()
            .map(String::as_str)
            .chain([main]);
        let bases = bases.map(str::to_owned).collect();
        let gone = Watched::<G>::bring(copy, &bases, &[request])?;
        let main = copy.base(main)?;
        let base = match &request.base {
            // A merge deleted it, and what it held is in main.
            ReviewBase::Branch(name) if gone.contains(name) => main.clone(),
            ReviewBase::Branch(name) => copy.base(name)?,
            ReviewBase::Commit(commit) => commit.clone(),
        };
        // GitHub moves the ref of a request a moment after its head can be read.
        if !copy.has(&[&request.head])? {
            return Err(CallersIndexError::NoHead(
                request.name.clone(),
                request.head.clone(),
            ));
        }
        Ok(Some(Ends { main, base }))
    }

    /// The commit that the head of `request` is compared with, by `copy` that holds both and the newest of `ends`: where the
    /// branch begins at a commit of another one, it is the last one of main before that.
    fn compared(
        (copy, ends): (&Mirror<'_>, &Ends),
        request: &UnderReview,
    ) -> Result<Option<Sha>, CallersIndexError> {
        Ok(match copy.fork(&ends.base, &request.head)? {
            Some(began) => copy.fork(&ends.main, &began)?,
            None => None,
        })
    }

    /// Reads the head of `request`, one of ours, whose commits `copy` holds, with the newest of `ends`.
    fn build_head(
        &self,
        (copy, ends): (&Mirror<'_>, &Ends),
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<Ended, CallersIndexError> {
        let head = &request.head;
        let base = Watched::<G>::compared((copy, ends), request)?;
        let shelf = self.shelf();
        let commits = Commits {
            copy,
            shelf: &shelf,
        };
        if let Some(why) = commits.spared(head, base.as_ref())? {
            request.keep_spared(&shelf, base.as_ref(), why)?;
            return Ok(Ended::Answered);
        }
        if let Some(base) = &base
            && shelf.is_due(base, None, now)?
        {
            match commits.nothing(base) {
                Some(nothing) => shelf.keep_none(base, None, nothing)?,
                None => {
                    let built = self.build(Place::Main, &shelf, (base, None), now)?;
                    if built == Ended::Stopped {
                        return Ok(built);
                    }
                }
            }
        }
        if !shelf.is_due(head, base.as_ref(), now)? {
            return Ok(Ended::Answered);
        }
        self.build(request.place(), &shelf, (head, base.as_ref()), now)
    }

    /// Keeps the traces of each request under review whose head has an index. One that gets none keeps none of the others
    /// back.
    fn trace(&self) -> Result<(), CallersIndexError> {
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        let mut due = Vec::new();
        for request in &requests {
            // Whoever asks for those of a change names its commit, whose index gives them.
            let Some(pr) = request.name.pull_request() else {
                continue;
            };
            let traces = TraceShelf::of(&self.duty.state, pr);
            let note = request.shelf(&self.duty.state).note(&request.head)?;
            if let Some(note) = note
                && traces.is_due(&request.head, &note)?
            {
                due.push((request, traces));
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.copy();
        let main = self.duty.mains.last(self.repo);
        let bases = due.iter().filter_map(|(request, _)| request.base.branch());
        let bases = bases.map(String::as_str).chain(main);
        let bases = bases.map(str::to_owned).collect();
        let requests: Vec<&UnderReview> =
            due.iter().map(|(request, _)| *request).collect();
        let gone = Watched::<G>::bring(&copy, &bases, &requests)?;
        let mut kept = Ok(());
        for (request, traces) in &due {
            let into = match &request.base {
                ReviewBase::Branch(name) => {
                    // What a base held that a merge deleted is in main.
                    let main = main.filter(|_| gone.contains(name));
                    copy.base(main.unwrap_or(name.as_str()))
                }
                ReviewBase::Commit(commit) => Ok(commit.clone()),
            };
            let traced = into.map_err(CallersIndexError::from);
            let traced =
                traced.and_then(|into| self.trace_one(&copy, (request, &into), traces));
            kept = kept.and(traced);
        }
        kept
    }

    /// Keeps the traces of `request`; none where its branch shares no commit with `into`, what it is compared with.
    fn trace_one(
        &self,
        copy: &Mirror<'_>,
        (request, into): (&UnderReview, &Sha),
        kept: &TraceShelf,
    ) -> Result<(), CallersIndexError> {
        let head = request.head.clone();
        let Some(base) = copy.fork(into, &head)? else {
            return Ok(());
        };
        let clone = copy.git_dir();
        let asked = Asked { clone, base, head };
        let shelf = request.shelf(&self.duty.state);
        if let Some(traces) = shelf.traces(&asked, &System::default())? {
            kept.keep(&traces)?;
        }
        Ok(())
    }
}
