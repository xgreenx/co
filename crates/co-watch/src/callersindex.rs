//! The index of who calls whom at the newest state of main of each repository with an open request, which the daemon
//! compiles from its own copy, and that of the head of each such request, which goes on from main's build.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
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
        Mutex,
        OnceLock,
    },
    thread,
    time::Duration,
};

use co_callers::{
    Asked,
    Index,
    MainBranch,
    NoIndex,
    NoWorkspace,
    Shelf,
    ShelfError,
    TraceShelf,
    Why,
    Workspaces,
};
use co_core::{
    Build,
    ConfigError,
    PullRequestRef,
    Repo,
    Sha,
    System,
    Whole as _,
};
use co_github::{
    GitHub,
    GitHubError,
    Mirror,
    Mirrors,
    Part,
};
use co_ledger::Projects;
use jiff::Timestamp;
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
        news::{
            Bell,
            BellNews,
        },
    },
    ends::{
        Begun,
        Builds,
        Whose,
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    standings::OpenRequests,
    state::StateError,
    turns::Turns,
};

/// How often the main branch of each repository is looked at, and so the least time between two builds of one.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// How long a commit is left alone whose build failed for a cause that may pass.
const AGAIN: Duration = Duration::from_secs(60 * 60);
/// How long a build waits for the runs of the queue before it goes beside them.
const WAITS: Duration = Duration::from_secs(60 * 60);
/// How long the newest commit of a repository beside stands without a push: a sample that repairs one nobody told of.
const STANDS: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the name of a main branch stands: another branch can become the main one while the old one stays.
const NAMED: Duration = Duration::from_secs(60 * 60);
/// Why a repository of no project here has no index.
const NOT_OURS: &str = "the repository stands in no project of `projects.toml`";

/// A request under review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnderReview {
    /// Which.
    pub pr: PullRequestRef,
    /// Its last commit.
    pub head: Sha,
    /// The branch it goes into.
    pub base: String,
    /// Whether the company opened it, from a branch of the repository's own: a stranger who may write opens one from there
    /// too.
    pub ours: bool,
    /// Whether it is a draft.
    pub draft: bool,
    /// When we last pushed to it, as far as it is known.
    pub pushed: Option<Timestamp>,
}

/// Tells the requests under review.
pub trait Reviewed: Send + Sync {
    /// Each repository that may have one.
    fn repositories(&self) -> BTreeSet<Repo>;

    /// Each open request of `repo`; none while they are not known.
    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>>;
}

impl Reviewed for OpenRequests {
    fn repositories(&self) -> BTreeSet<Repo> {
        self.told().repositories()
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        self.told().under_review(repo)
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
    /// It was a stranger's, and [`Compiles::stop`] ended it.
    #[error("it was stopped, and goes on later")]
    Stopped,
}

/// The folder that a build goes on in: each holds what the last build there left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// That of the main branch.
    Main,
    /// That of the open request of this number, which begins as a copy of main's.
    Request(u64),
    /// The same of a stranger's request, made anew for each commit: one alone that was stopped goes on there. Nothing that its
    /// code says is told in its words.
    Stranger(u64),
    /// The same folder, for the commit of the main branch that the stranger's head is compared with: it is read as our own.
    StrangersBase(u64),
}

/// Who waits for a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Nobody: it goes behind all else on this machine.
    AtLeisure,
    /// The author of a request: behind the build of a main branch too, which the next request may have to wait for.
    Awaited,
}

/// Makes the index of a commit on this machine.
pub trait Compiles: Send + Sync {
    /// Whether runs of the queue go on or wait here, behind which a build stands.
    fn is_busy(&self) -> bool;

    /// The index of `commit` of `repo`, which the repository at `copy` holds, built `at` a folder and a pace; else why there is
    /// none.
    fn index(
        &self,
        repo: &Repo,
        at: (Place, Pace),
        copy: &Path,
        commit: &Sha,
    ) -> Result<Index, Unmade>;

    /// Ends the build of the stranger's request `number` of `repo` within a few seconds, with [`Unmade::Stopped`].
    fn stop(&self, repo: &Repo, number: u64);

    /// Removes what the builds left of each repository that `open` does not name, and of each request that it does not.
    fn keep_only(&self, open: &BTreeMap<Repo, BTreeSet<u64>>);
}

/// What tells the duty of a push.
pub struct IndexNews {
    bell: Bell,
    pushed: Arc<Mutex<BTreeSet<(Repo, String)>>>,
}

/// Where the duty hears it.
#[derive(Clone)]
pub struct IndexHeard {
    rung: BellNews,
    /// The branches pushed to since the last look.
    pushed: Arc<Mutex<BTreeSet<(Repo, String)>>>,
}

impl IndexNews {
    /// What hears, and what the duty takes from it.
    pub fn of() -> (IndexNews, IndexHeard) {
        let (bell, rung) = Bell::hung();
        let pushed = Arc::new(Mutex::default());
        let heard = IndexHeard {
            rung,
            pushed: Arc::clone(&pushed),
        };
        (IndexNews { bell, pushed }, heard)
    }
}

impl Hears for IndexNews {
    fn hear(&self, event: &GitHubEvent) {
        if let (Kind::Push, Some(branch)) = (event.kind, &event.branch) {
            self.pushed
                .lock()
                .whole()
                .insert((event.repo.clone(), branch.clone()));
            self.bell.ring();
        }
    }
}

/// The duty: it keeps the index of the newest commit of the main branch, and the traces of each head under review, for
/// each repository with an open request.
pub struct CallersIndex<G> {
    /// Names the main branch of a repository.
    pub github: Arc<G>,
    /// The folder below which the indexes and the traces are kept.
    pub state: PathBuf,
    /// The copies that tell what a request changes. Nobody else fetches into them.
    pub mirrors: Mirrors,
    /// The copies that a name is looked for in, of the newest commit alone. Nobody else fetches into them.
    pub beside: Mirrors,
    /// The repositories whose newest commit came into `beside`, but for those pushed to since.
    pub newest: BTreeMap<Repo, Newest>,
    /// Tells which repositories make a project.
    pub build: Build,
    /// Tells whose requests are open.
    pub reviewed: Arc<dyn Reviewed>,
    /// Makes the indexes: one at a time for ourselves, and one for strangers beside it.
    pub compiler: Arc<dyn Compiles>,
    /// What tells of a push.
    pub heard: IndexHeard,
    /// The main branch of each repository, as GitHub told it since the start.
    pub mains: BTreeMap<Repo, Main>,
    /// When the main branch of each was last looked at.
    pub looked: BTreeMap<Repo, Timestamp>,
    /// Since when the build of each waits for the queue.
    pub waits: BTreeMap<Repo, Timestamp>,
    /// Since when a stranger's head waits for it.
    pub stranger_waits: Option<Timestamp>,
    /// The build of one, which goes on beside the passes.
    pub building: Option<Building>,
    /// The request whose head was built last of the strangers': those behind it are next.
    pub last_stranger: Option<PullRequestRef>,
}

/// The build of a stranger's head, on a thread of its own.
pub struct Building {
    /// Whose head.
    pub pr: PullRequestRef,
    /// Its end, once it came.
    pub ended: Arc<OnceLock<Ended>>,
}

/// How the build of a stranger's head came to an end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// With an answer, which is kept.
    Answered,
    /// By one of ours that came, or by a restart of the daemon that waits. It goes on later.
    Stopped,
    /// With an answer that was not kept: why.
    Unkept(String),
}

/// Makes the indexes of one repository.
struct Builder {
    compiler: Arc<dyn Compiles>,
    repo: Repo,
    copy: PathBuf,
}

impl Builder {
    fn index(&self, at: (Place, Pace), commit: &Sha) -> Result<Index, Unmade> {
        let made = self.compiler.index(&self.repo, at, &self.copy, commit);
        made.inspect_err(|why| {
            tracing::warn!(repo = %self.repo, ?at, %commit, %why, "no index of callers");
        })
    }
}

/// The build of a stranger's head.
struct StrangerBuild {
    builder: Builder,
    /// The number of the request.
    number: u64,
    head: Sha,
    /// The commit that it is compared with.
    base: Option<Sha>,
    /// Whether that one has to be built too.
    with_base: bool,
    /// The builds that a restart waits for.
    builds: Builds,
    /// Where the indexes of the main branch's commits are kept.
    bases: Shelf,
}

impl StrangerBuild {
    /// Builds both in the request's own folder, since one of ours may need main's. That the commit it is compared with gives
    /// none is not kept, so that a request of ours tries it.
    fn run(self, now: Timestamp) -> Result<Ended, CallersIndexError> {
        if let Some(base) = self.base.as_ref().filter(|_| self.with_base) {
            let at = (Place::StrangersBase(self.number), Pace::AtLeisure);
            let Some(begun) = self.begin(base)? else {
                return Ok(Ended::Stopped);
            };
            match self.builder.index(at, base) {
                Ok(index) => self.bases.keep(&index, None)?,
                Err(Unmade::Stopped) => return Ok(Ended::Stopped),
                Err(Unmade::ByCommit(_) | Unmade::ForNow(_)) => {}
            }
            drop(begun);
        }
        let Some(begun) = self.begin(&self.head)? else {
            return Ok(Ended::Stopped);
        };
        let shelf = self.bases.stranger_s(self.number);
        let at = (Place::Stranger(self.number), Pace::AtLeisure);
        let made = self.builder.index(at, &self.head);
        let kept =
            Built { shelf: &shelf, now }.keep(made, (&self.head, self.base.as_ref()));
        drop(begun);
        kept
    }

    /// Has a restart of the daemon wait for the build of `commit`; none where one waits already.
    fn begin(&self, commit: &Sha) -> Result<Option<Begun>, CallersIndexError> {
        let what = (&self.builder.repo, commit);
        let begun = self.builds.begin(Whose::Strangers, what);
        begun.map_err(CallersIndexError::Begin)
    }
}

/// Where the outcome of a build is kept.
struct Built<'s> {
    shelf: &'s Shelf,
    now: Timestamp,
}

impl Built<'_> {
    /// Keeps what the build of `commit`, compared with `base`, `made`; of one that was stopped nothing.
    fn keep(
        self,
        made: Result<Index, Unmade>,
        (commit, base): (&Sha, Option<&Sha>),
    ) -> Result<Ended, CallersIndexError> {
        let why = match made {
            Ok(index) => {
                self.shelf.keep(&index, base)?;
                return Ok(Ended::Answered);
            }
            Err(Unmade::Stopped) => return Ok(Ended::Stopped),
            Err(Unmade::ByCommit(why)) => NoIndex::Never(Why::Hindered(why)),
            Err(Unmade::ForNow(why)) => NoIndex::NotNow {
                why,
                again: self.now + AGAIN,
            },
        };
        self.shelf.keep_none(commit, base, why)?;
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

/// The main branch of a repository, as GitHub named it.
#[derive(Clone, Debug)]
pub struct Main {
    /// Its name.
    pub name: String,
    /// When GitHub was asked for it.
    pub asked: Timestamp,
}

/// The newest commits of the branches that a request is compared with.
struct Ends {
    /// Of the main branch.
    main: Sha,
    /// Of the branch that the request goes into.
    base: Sha,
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
    /// The index was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
    /// A restart would not know of the build.
    #[error("the lock of a build: {0}")]
    Begin(io::Error),
    /// No thread began for a stranger's head.
    #[error("no thread for the build of a stranger's head: {0}")]
    Thread(io::Error),
    /// What the build of a stranger's head gave was not kept.
    #[error("the build of a stranger's head: {0}")]
    Unkept(String),
}

impl<G: GitHub + Send + Sync + 'static> Duty for CallersIndex<G> {
    const NAME: &'static str = "callers-index";
    const EVERY: Duration = EVERY;
    /// Pushes come close together, and the first tells of all.
    const REST: Duration = Duration::from_secs(60);
    type Told = KeepsNothing;
    type Error = CallersIndexError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.heard.rung.taken())
    }

    /// The heads of our requests go first, whichever the repository, then the main branches and at last the strangers' heads.
    /// One repository that fails keeps none of the others back.
    fn pass(
        &mut self,
        _told: &mut KeepsNothing,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CallersIndexError> {
        let repos = self.reviewed.repositories();
        let open: Option<BTreeMap<Repo, BTreeSet<u64>>> = repos
            .iter()
            .map(|repo| {
                let requests = self.reviewed.under_review(repo)?;
                let numbers = requests.iter().map(|request| request.pr.number);
                Some((repo.clone(), numbers.collect()))
            })
            .collect();
        // While the requests are not known, neither is what no build needs any more. After a start no repository is.
        if let Some(open) = open.filter(|open| !open.is_empty()) {
            self.compiler.keep_only(&open);
        }
        let mut kept = self.fetch_beside(now);
        let projects = Projects::of(&self.build)?;
        let mut turns = Turns::of(&self.state)?;
        for repo in &repos {
            if projects.of_repo(repo).next().is_some() {
                if !self.mains.contains_key(repo) {
                    kept = kept.and(self.main_of(repo, now).map(drop));
                }
                kept = kept.and(self.watched(repo).forget());
            }
            kept = kept.and(self.watched(repo).trace());
        }
        let mut tried = BTreeSet::new();
        kept = kept.and(self.build_ours((&mut turns, &mut tried), &projects, now));
        let mut followed: Vec<_> = repos.iter().cloned().collect();
        followed.sort_by_cached_key(|repo| Reverse(self.last_push(repo)));
        if !followed.is_empty() {
            turns.lines.mains.keep_only(&followed);
        }
        turns.lines.mains.join(&followed);
        for repo in turns.lines.mains.waiting().to_vec() {
            kept = kept.and(self.keep(&repo, &projects, &mut turns, now));
            // One that came meanwhile waits for no other main branch.
            kept = kept.and(self.build_ours((&mut turns, &mut tried), &projects, now));
        }
        kept.and(self.build_stranger_s(&repos, &projects, now))
            .map(|()| Vec::new())
    }
}

impl<G: GitHub> CallersIndex<G> {
    /// When we last pushed to an open request of `repo`.
    fn last_push(&self, repo: &Repo) -> Option<Timestamp> {
        let requests = self.reviewed.under_review(repo)?;
        requests.iter().filter_map(|request| request.pushed).max()
    }

    /// Brings the newest commit of each repository beside one under review where it never came, its main branch was pushed
    /// to, or it is older than [`STANDS`] at `now`. One that does not come is asked for at the next pass too, and keeps none
    /// of the others back.
    fn fetch_beside(&mut self, now: Timestamp) -> Result<(), CallersIndexError> {
        let pushed = mem::take(&mut *self.heard.pushed.lock().whole());
        let moved =
            |repo: &Repo, main: &str| pushed.contains(&(repo.clone(), main.to_owned()));
        self.newest.retain(|repo, newest| {
            newest.came + STANDS > now && !moved(repo, &newest.main)
        });
        let projects = Projects::of(&self.build)?;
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
        let main = self.github.repo_default_branch(repo)?;
        self.beside.of(repo).fetch_newest()?;
        Ok(Newest { main, came: now })
    }

    /// The name of the main branch of `repo`, as GitHub tells it at least every [`NAMED`].
    fn main_of(
        &mut self,
        repo: &Repo,
        now: Timestamp,
    ) -> Result<String, CallersIndexError> {
        let named = self.mains.get(repo);
        if let Some(main) = named.filter(|main| main.asked + NAMED > now) {
            return Ok(main.name.clone());
        }
        let name = self.github.repo_default_branch(repo)?;
        let main = Main {
            name: name.clone(),
            asked: now,
        };
        self.mains.insert(repo.clone(), main);
        Ok(name)
    }

    /// Builds the head of each open request of ours that is due and not among `tried`, in the order of `turns`: whoever
    /// waited longest is next. One that comes while another is built has its turn too.
    fn build_ours(
        &self,
        (turns, tried): (&mut Turns, &mut BTreeSet<(PullRequestRef, Sha)>),
        projects: &Projects,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let mut kept = Ok(());
        loop {
            let repos = self.reviewed.repositories();
            let mut due = Vec::new();
            // Before the requests are known, none of them is let go.
            let mut known = !repos.is_empty();
            for repo in &repos {
                known &= self.reviewed.under_review(repo).is_some();
                if projects.of_repo(repo).next().is_none() {
                    continue;
                }
                match self.watched(repo).due_heads(true, now) {
                    Ok(heads) => due.extend(heads),
                    Err(error) => {
                        known = false;
                        kept = kept.and(Err(error));
                    }
                }
            }
            // Those that are due together, as all are by a new clippy, go by what is worked on.
            due.sort_by_key(|one| Reverse(one.pushed));
            let waiting: Vec<_> = due.iter().map(|one| one.pr.clone()).collect();
            if known {
                turns.lines.requests.keep_only(&waiting);
            }
            turns.lines.requests.join(&waiting);
            let next = turns.lines.requests.waiting().iter().find_map(|pr| {
                due.iter().find(|one| {
                    one.pr == *pr
                        && self.mains.contains_key(&pr.repo)
                        && !tried.contains(&(pr.clone(), one.head.clone()))
                })
            });
            let Some(next) = next else {
                return kept.and(turns.save().map_err(CallersIndexError::from));
            };
            tried.insert((next.pr.clone(), next.head.clone()));
            turns.lines.requests.begins(&next.pr);
            kept = kept.and(turns.save().map_err(CallersIndexError::from));
            let watched = self.watched(&next.pr.repo);
            kept = kept.and(watched.build_request(next, now));
            kept = kept.and(watched.trace());
        }
    }

    /// Keeps the index of the newest commit of `repo` where it is due.
    fn keep(
        &mut self,
        repo: &Repo,
        projects: &Projects,
        turns: &mut Turns,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        if self.looked.get(repo).is_some_and(|at| *at + EVERY > now) {
            return Ok(());
        }
        if projects.of_repo(repo).next().is_none() {
            self.looked.insert(repo.clone(), now);
            let main = MainBranch::Unread(NOT_OURS.to_owned());
            return Ok(self.watched(repo).shelf().keep_main(&main)?);
        }
        let main = self.main_of(repo, now)?;
        let due = self.watched(repo).due(&main, now).inspect_err(|_| {
            // It may have another name by now: the next look asks.
            self.mains.remove(repo);
        });
        let Some(newest) = due? else {
            self.looked.insert(repo.clone(), now);
            self.waits.remove(repo);
            return Ok(());
        };
        let since = *self.waits.entry(repo.clone()).or_insert(now);
        if self.compiler.is_busy() && since + WAITS > now {
            return Ok(());
        }
        self.waits.remove(repo);
        self.looked.insert(repo.clone(), now);
        turns.lines.mains.begins(repo);
        let saved = turns.save().map_err(CallersIndexError::from);
        let at = (Place::Main, Pace::Awaited);
        let watched = self.watched(repo);
        saved.and(watched.build(at, &watched.shelf(), (&newest, None), now))
    }

    /// Ends the build of a stranger's head that goes on, since one of ours is to begin.
    fn stop_stranger_s(&self) {
        if let Some(building) = &self.building
            && building.ended.get().is_none()
        {
            let pr = &building.pr;
            tracing::info!(%pr, "the build of a stranger's head is stopped for one of ours");
            self.compiler.stop(&pr.repo, pr.number);
        }
    }

    /// Has a thread of its own build the head of one stranger's request of `repos` that is due, behind the queue as main waits:
    /// each request in its turn, and one that was stopped again. It begins once every head of ours is built.
    fn build_stranger_s(
        &mut self,
        repos: &BTreeSet<Repo>,
        projects: &Projects,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        if let Some(Building { pr, ended }) = &self.building {
            let Some(ended) = ended.get().cloned() else {
                return Ok(());
            };
            if ended != Ended::Stopped {
                self.last_stranger = Some(pr.clone());
            }
            self.building = None;
            if let Ended::Unkept(why) = ended {
                return Err(CallersIndexError::Unkept(why));
            }
        }
        let mut due = Vec::new();
        for repo in repos {
            if projects.of_repo(repo).next().is_some() && self.mains.contains_key(repo) {
                due.extend(self.watched(repo).due_heads(false, now)?);
            }
        }
        let had_its_turn = |pr: &PullRequestRef| self.last_stranger.as_ref() >= Some(pr);
        let Some(next) = due
            .into_iter()
            .min_by_key(|request| (had_its_turn(&request.pr), request.pr.clone()))
        else {
            self.stranger_waits = None;
            return Ok(());
        };
        let since = *self.stranger_waits.get_or_insert(now);
        if self.compiler.is_busy() && since + WAITS > now {
            return Ok(());
        }
        self.stranger_waits = None;
        let build = self.watched(&next.pr.repo).stranger_s(&next, now);
        // One whose commits do not come had its turn too.
        let Some(build) =
            build.inspect_err(|_| self.last_stranger = Some(next.pr.clone()))?
        else {
            return Ok(());
        };
        let named = thread::Builder::new().name("co stranger's build".to_owned());
        let part = Part::here();
        let ended = Arc::new(OnceLock::new());
        let end = Arc::clone(&ended);
        let run = move || {
            let ran = AssertUnwindSafe(|| part.does(|| build.run(now)));
            let ran = match panic::catch_unwind(ran) {
                Ok(ran) => ran.map_err(|error| error.to_string()),
                Err(_) => Err("it panicked".to_owned()),
            };
            end.get_or_init(|| ran.unwrap_or_else(Ended::Unkept));
        };
        named.spawn(run).map_err(CallersIndexError::Thread)?;
        self.building = Some(Building { pr: next.pr, ended });
        Ok(())
    }

    fn watched<'d>(&'d self, repo: &'d Repo) -> Watched<'d, G> {
        Watched { duty: self, repo }
    }
}

impl<G: GitHub> Watched<'_, G> {
    fn shelf(&self) -> Shelf {
        Shelf::of(&self.duty.state, self.repo)
    }

    /// The one that keeps the head of `request`.
    fn shelf_of(&self, request: &UnderReview) -> Shelf {
        match request.ours {
            true => self.shelf(),
            false => self.shelf().stranger_s(request.pr.number),
        }
    }

    /// Whether `commit` is to be read into `shelf` at `now`: nobody did yet, or what stood in the way may have passed.
    fn is_due(
        shelf: &Shelf,
        commit: &Sha,
        now: Timestamp,
    ) -> Result<bool, CallersIndexError> {
        let note = shelf.note(commit)?;
        Ok(note.is_none_or(|note| note.is_due(now)))
    }

    /// The newest commit of the branch `main` where it is to be read. Where cargo has nothing to compile there, that is
    /// kept, and no build is due.
    fn due(&self, main: &str, now: Timestamp) -> Result<Option<Sha>, CallersIndexError> {
        let copy = self.duty.mirrors.of(self.repo);
        copy.fetch(&[main.to_owned()].into(), &BTreeSet::new())?;
        let newest = copy.base(main)?;
        let shelf = self.shelf();
        shelf.keep_main(&MainBranch::At(newest.clone()))?;
        if !Watched::<G>::is_due(&shelf, &newest, now)? {
            return Ok(None);
        }
        if let Some(nothing) = Watched::<G>::nothing(&copy, &newest) {
            shelf.keep_none(&newest, None, nothing)?;
            return Ok(None);
        }
        Ok(Some(newest))
    }

    /// That cargo has nothing to compile at `commit` of `copy`; none where it has. Where git gives no answer, the build says
    /// why.
    fn nothing(copy: &Mirror<'_>, commit: &Sha) -> Option<NoIndex> {
        match Workspaces::of(copy.git_dir(), commit, &System::default()) {
            Ok(_) | Err(NoWorkspace::Run(_)) => None,
            Err(NoWorkspace::NoRust) => Some(NoIndex::Never(Why::NoCode)),
            Err(nothing @ NoWorkspace::NoLock) => {
                Some(NoIndex::Never(Why::Hindered(nothing.to_string())))
            }
        }
    }

    /// Makes the index of `commit` at `at` and keeps it on `shelf`, or why there is none; `base` is the commit that it is
    /// compared with. A restart of the daemon waits for its end; while one waits, nothing is built or kept.
    fn build(
        &self,
        at: (Place, Pace),
        shelf: &Shelf,
        (commit, base): (&Sha, Option<&Sha>),
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let begun = Builds::of(&self.duty.state).begin(Whose::Ours, (self.repo, commit));
        let Some(begun) = begun.map_err(CallersIndexError::Begin)? else {
            tracing::info!(repo = %self.repo, %commit, "no index of callers is built while a restart of the daemon waits");
            return Ok(());
        };
        self.duty.stop_stranger_s();
        let made = self.builder().index(at, commit);
        let kept = Built { shelf, now }.keep(made, (commit, base)).map(drop);
        drop(begun);
        kept
    }

    fn builder(&self) -> Builder {
        Builder {
            compiler: Arc::clone(&self.duty.compiler),
            repo: self.repo.clone(),
            copy: Mirrors::git_dir(&self.duty.mirrors.folder, self.repo),
        }
    }

    /// Lets go what is kept of the heads that no open request has any more.
    fn forget(&self) -> Result<(), CallersIndexError> {
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        let (ours, strangers): (Vec<_>, Vec<_>) =
            requests.iter().partition(|request| request.ours);
        self.shelf().keep_only(
            &ours.iter().map(|one| one.head.clone()).collect(),
            &strangers
                .iter()
                .map(|one| (one.pr.number, one.head.clone()))
                .collect(),
        )?;
        Ok(())
    }

    /// The open requests, `ours` or those of strangers, whose head is to be read. A stranger's draft is none.
    fn due_heads(
        &self,
        ours: bool,
        now: Timestamp,
    ) -> Result<Vec<UnderReview>, CallersIndexError> {
        let shelf = self.shelf();
        let requests = self.duty.reviewed.under_review(self.repo);
        let mut due = Vec::new();
        for request in requests.unwrap_or_default() {
            if request.ours != ours || (request.draft && !ours) {
                continue;
            }
            let is_due = match self.shelf_of(&request).note(&request.head)? {
                None => true,
                Some(note) if note.is_due(now) => true,
                // What fails with its base is no reason to compile a stranger's again.
                Some(_) if !ours => false,
                Some(note) => match note.base {
                    Some(base) => Watched::<G>::is_due(&shelf, &base, now)?,
                    None => false,
                },
            };
            if is_due {
                due.push(request);
            }
        }
        Ok(due)
    }

    /// Reads the head of `request`, one of ours, and before it the commit of main where its branch began: what the head
    /// brings is told by the two. The author waits for it, so no run of the queue goes first.
    fn build_request(
        &self,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let copy = self.duty.mirrors.of(self.repo);
        match self.fetched(&copy, request)? {
            Some(ends) => self.build_head((&copy, &ends), request, now),
            None => Ok(()),
        }
    }

    /// Brings into `copy` the commits of `request` and the newest of the main branch; none until that has a name.
    fn fetched(
        &self,
        copy: &Mirror<'_>,
        request: &UnderReview,
    ) -> Result<Option<Ends>, CallersIndexError> {
        let Some(main) = self.duty.mains.get(self.repo) else {
            return Ok(None);
        };
        let gone = copy.fetch(
            &[&request.base, &main.name].map(String::clone).into(),
            &[request.pr.number].into(),
        )?;
        let main = copy.base(&main.name)?;
        let base = match gone.contains(&request.base) {
            // A merge deleted it, and what it held is in main.
            true => main.clone(),
            false => copy.base(&request.base)?,
        };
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

    /// The build of the head of `request`, a stranger's; none where there is nothing to build, which is kept.
    fn stranger_s(
        &self,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<Option<StrangerBuild>, CallersIndexError> {
        let copy = self.duty.mirrors.of(self.repo);
        let Some(ends) = self.fetched(&copy, request)? else {
            return Ok(None);
        };
        let base = Watched::<G>::compared((&copy, &ends), request)?;
        if let Some(nothing) = Watched::<G>::nothing(&copy, &request.head) {
            self.shelf_of(request)
                .keep_none(&request.head, base.as_ref(), nothing)?;
            return Ok(None);
        }
        let bases = self.shelf();
        let with_base = match &base {
            Some(base) => {
                Watched::<G>::is_due(&bases, base, now)?
                    && Watched::<G>::nothing(&copy, base).is_none()
            }
            None => false,
        };
        Ok(Some(StrangerBuild {
            builder: self.builder(),
            number: request.pr.number,
            head: request.head.clone(),
            base,
            with_base,
            builds: Builds::of(&self.duty.state),
            bases,
        }))
    }

    /// Reads the head of `request`, one of ours, whose commits `copy` holds, with the newest of `ends`.
    fn build_head(
        &self,
        (copy, ends): (&Mirror<'_>, &Ends),
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let head = &request.head;
        let base = Watched::<G>::compared((copy, ends), request)?;
        let shelf = self.shelf();
        if let Some(nothing) = Watched::<G>::nothing(copy, head) {
            return Ok(shelf.keep_none(head, base.as_ref(), nothing)?);
        }
        if let Some(base) = &base
            && Watched::<G>::is_due(&shelf, base, now)?
        {
            match Watched::<G>::nothing(copy, base) {
                Some(nothing) => shelf.keep_none(base, None, nothing)?,
                None => {
                    let at = (Place::Main, Pace::Awaited);
                    self.build(at, &shelf, (base, None), now)?;
                }
            }
        }
        if !Watched::<G>::is_due(&shelf, head, now)? {
            return Ok(());
        }
        let at = (Place::Request(request.pr.number), Pace::Awaited);
        self.build(at, &shelf, (head, base.as_ref()), now)
    }

    /// Keeps the traces of each request under review whose head has an index. One that gets none keeps none of the others
    /// back.
    fn trace(&self) -> Result<(), CallersIndexError> {
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        let mut due = Vec::new();
        for request in &requests {
            let traces = TraceShelf::of(&self.duty.state, &request.pr);
            if !traces.holds(&request.head)?
                && self.shelf_of(request).holds(&request.head)?
            {
                due.push((request, traces));
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.duty.mirrors.of(self.repo);
        let main = self.duty.mains.get(self.repo).map(|main| &main.name);
        let bases = due.iter().map(|(request, _)| &request.base);
        let gone = copy.fetch(
            &bases.chain(main).cloned().collect(),
            &due.iter().map(|(request, _)| request.pr.number).collect(),
        )?;
        let mut kept = Ok(());
        for (request, traces) in &due {
            // What a base held that a merge deleted is in main.
            let base = main.filter(|_| gone.contains(&request.base));
            let into = base.unwrap_or(&request.base);
            kept = kept.and(self.trace_one(&copy, (request, into), traces));
        }
        kept
    }

    /// Keeps the traces of `request`; none where its branch shares no commit with the branch `into` which it goes.
    fn trace_one(
        &self,
        copy: &Mirror<'_>,
        (request, into): (&UnderReview, &str),
        kept: &TraceShelf,
    ) -> Result<(), CallersIndexError> {
        let head = request.head.clone();
        let Some(base) = copy.fork(&copy.base(into)?, &head)? else {
            return Ok(());
        };
        let clone = copy.git_dir();
        let asked = Asked { clone, base, head };
        let shelf = self.shelf_of(request);
        if let Some(traces) = shelf.traces(&asked, &System::default())? {
            kept.keep(&traces)?;
        }
        Ok(())
    }
}
