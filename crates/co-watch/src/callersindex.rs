//! The index of who calls whom at the newest state of main of each repository with an open request, which the daemon
//! compiles from its own copy, and that of the head of each such request, which goes on from main's build.

use std::{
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
        Mutex,
    },
    time::Duration,
};

use co_callers::{
    Asked,
    Index,
    Missing,
    NoWorkspace,
    Shelf,
    ShelfError,
    TraceShelf,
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
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    standings::OpenRequests,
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
    /// Whether the company opened it: a stranger who may write opens one from a branch of the repository's own too.
    pub ours: bool,
    /// Whether it is a draft.
    pub draft: bool,
}

/// Why a commit has no index.
trait Stands {
    /// Whether that still holds for `version` of this program at `now`, so that nobody tries again.
    fn stands(&self, version: &str, now: Timestamp) -> bool;
}

impl Stands for Missing {
    fn stands(&self, version: &str, now: Timestamp) -> bool {
        match &self.tried {
            Some(tried) => tried == version,
            None => self.at + AGAIN > now,
        }
    }
}

/// Tells the requests under review.
pub trait Reviewed: Send + Sync {
    /// Each repository that may have one.
    fn repositories(&self) -> BTreeSet<Repo>;

    /// Each open request of `repo` whose branch is the repository's own; none while they are not known.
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
}

/// The folder that a build goes on in: each holds what the last build there left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// That of the main branch.
    Main,
    /// That of the open request of this number, which begins as a copy of main's.
    Request(u64),
}

/// Makes the index of a commit on this machine.
pub trait Compiles: Send {
    /// Whether runs of the queue go on or wait here, behind which a build stands.
    fn is_busy(&self) -> bool;

    /// The index of `commit` of `repo`, which the repository at `copy` holds, built at `place`; else why there is none.
    fn index(
        &self,
        repo: &Repo,
        place: Place,
        copy: &Path,
        commit: &Sha,
    ) -> Result<Index, Unmade>;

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
    /// Makes the indexes, one at a time.
    pub compiler: Box<dyn Compiles>,
    /// This program's version: another one tries again what gave no index.
    pub version: String,
    /// What tells of a push.
    pub heard: IndexHeard,
    /// The main branch of each repository, as GitHub told it since the start.
    pub mains: BTreeMap<Repo, Main>,
    /// When the main branch of each was last looked at.
    pub looked: BTreeMap<Repo, Timestamp>,
    /// Since when the build of each waits for the queue.
    pub waits: BTreeMap<Repo, Timestamp>,
    /// The heads of each that left main before its oldest index: none of so old a commit is made any more.
    pub without: BTreeMap<Repo, BTreeSet<Untraced>>,
}

/// A head that has no traces for want of an index, and the branch that it merges into.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Untraced {
    head: Sha,
    base: String,
}

impl Untraced {
    fn of(request: &UnderReview) -> Untraced {
        Untraced {
            head: request.head.clone(),
            base: request.base.clone(),
        }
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
    /// The projects do not read.
    #[error(transparent)]
    Projects(#[from] ConfigError),
    /// The index was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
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
        // While the requests are not known, neither is what no build needs any more.
        if let Some(open) = open {
            self.compiler.keep_only(&open);
        }
        self.without.retain(|repo, _| repos.contains(repo));
        let mut kept = self.fetch_beside(now);
        let projects = Projects::of(&self.build)?;
        for repo in &repos {
            kept = kept.and(self.keep(repo, &projects, now));
            if projects.of_repo(repo).next().is_some() {
                kept = kept.and(self.watched(repo).build_heads(now));
            }
            kept = kept.and(self.trace(repo));
        }
        kept.map(|()| Vec::new())
    }
}

impl<G: GitHub> CallersIndex<G> {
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

    /// Keeps the index of the newest commit of `repo` where it is due, and the traces that waited for it.
    fn keep(
        &mut self,
        repo: &Repo,
        projects: &Projects,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        if self.looked.get(repo).is_some_and(|at| *at + EVERY > now) {
            return Ok(());
        }
        if projects.of_repo(repo).next().is_none() {
            self.looked.insert(repo.clone(), now);
            let missing = Missing {
                commit: None,
                at: now,
                why: NOT_OURS.to_owned(),
                tried: None,
                no_code: false,
            };
            return Ok(self.watched(repo).shelf().keep_missing(&missing)?);
        }
        let named = self.mains.get(repo);
        let main = match named.filter(|main| main.asked + NAMED > now) {
            Some(main) => main.name.clone(),
            None => {
                let name = self.github.repo_default_branch(repo)?;
                let main = Main {
                    name: name.clone(),
                    asked: now,
                };
                self.mains.insert(repo.clone(), main);
                name
            }
        };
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
        self.watched(repo).build(&newest, now)
    }

    /// Keeps the traces of each request of `repo` that has none, but for the heads that no index stands before.
    fn trace(&mut self, repo: &Repo) -> Result<(), CallersIndexError> {
        let mut without = self.without.remove(repo).unwrap_or_default();
        let traced = self.watched(repo).trace(&mut without);
        self.without.insert(repo.clone(), without);
        traced
    }

    fn watched<'d>(&'d self, repo: &'d Repo) -> Watched<'d, G> {
        Watched { duty: self, repo }
    }
}

impl<G: GitHub> Watched<'_, G> {
    fn shelf(&self) -> Shelf {
        Shelf::of(&self.duty.state, self.repo)
    }

    /// The newest commit of the branch `main` where it has no index and is not known to give none. Where cargo has nothing
    /// to compile there, that is kept, and no build is due.
    fn due(&self, main: &str, now: Timestamp) -> Result<Option<Sha>, CallersIndexError> {
        let copy = self.duty.mirrors.of(self.repo);
        copy.fetch(&[main.to_owned()].into(), &BTreeSet::new())?;
        let newest = copy.base(main)?;
        let shelf = self.shelf();
        let gave_none = shelf.missing()?.is_some_and(|missing| {
            missing.commit.as_ref() == Some(&newest)
                && missing.stands(&self.duty.version, now)
        });
        if gave_none || shelf.holds(&newest)? {
            return Ok(None);
        }
        let nothing = match Workspaces::of(copy.git_dir(), &newest, &System::default()) {
            Err(nothing @ (NoWorkspace::NoRust | NoWorkspace::NoLock)) => nothing,
            // Where git gives no answer, the build says why.
            Ok(_) | Err(NoWorkspace::Run(_)) => return Ok(Some(newest)),
        };
        shelf.keep_missing(&self.nothing(newest, &nothing, now))?;
        Ok(None)
    }

    /// That cargo has nothing to compile at `commit`.
    fn nothing(&self, commit: Sha, nothing: &NoWorkspace, now: Timestamp) -> Missing {
        Missing {
            commit: Some(commit),
            at: now,
            why: nothing.to_string(),
            tried: Some(self.duty.version.clone()),
            no_code: matches!(nothing, NoWorkspace::NoRust),
        }
    }

    /// Makes the index of `commit` at `place`, or says why there is none.
    fn make(&self, place: Place, commit: &Sha, now: Timestamp) -> Result<Index, Missing> {
        let copy = Mirrors::git_dir(&self.duty.mirrors.folder, self.repo);
        let made = self.duty.compiler.index(self.repo, place, &copy, commit);
        made.map_err(|why| {
            tracing::warn!(repo = %self.repo, ?place, %commit, %why, "no index of callers");
            Missing {
                commit: Some(commit.clone()),
                at: now,
                why: why.to_string(),
                tried: matches!(why, Unmade::ByCommit(_))
                    .then(|| self.duty.version.clone()),
                no_code: false,
            }
        })
    }

    /// Makes the index of `commit`, one of main, and keeps it, or why there is none.
    fn build(&self, commit: &Sha, now: Timestamp) -> Result<(), CallersIndexError> {
        match self.make(Place::Main, commit, now) {
            Ok(index) => self.shelf().keep(&index)?,
            Err(why) => self.shelf().keep_missing(&why)?,
        }
        Ok(())
    }

    /// Keeps the index of the head of each open request of ours, or why it has none, and before it that of the commit where
    /// its branch began: what the head brings is told by the two. The author waits for it, so no run of the queue goes
    /// first. A stranger's code runs nowhere here: its build scripts could do what they like.
    fn build_heads(&self, now: Timestamp) -> Result<(), CallersIndexError> {
        let shelf = self.shelf();
        let Some(mut requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        requests.retain(|request| request.ours);
        shelf.keep_heads(&requests.iter().map(|one| one.head.clone()).collect())?;
        let mut due = Vec::new();
        for request in requests {
            let missing = shelf.unmade(&request.head)?;
            let gave_none =
                missing.is_some_and(|missing| missing.stands(&self.duty.version, now));
            if !gave_none && !shelf.holds(&request.head)? {
                due.push(request);
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.duty.mirrors.of(self.repo);
        copy.fetch(
            &due.iter().map(|request| request.base.clone()).collect(),
            &due.iter().map(|request| request.pr.number).collect(),
        )?;
        let mut kept = Ok(());
        for request in &due {
            kept = kept.and(self.build_head(&shelf, &copy, request, now));
        }
        kept
    }

    /// The same for `request` alone, whose commits `copy` holds.
    fn build_head(
        &self,
        shelf: &Shelf,
        copy: &Mirror<'_>,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let head = &request.head;
        if let Err(nothing @ (NoWorkspace::NoRust | NoWorkspace::NoLock)) =
            Workspaces::of(copy.git_dir(), head, &System::default())
        {
            let nothing = self.nothing(head.clone(), &nothing, now);
            return Ok(shelf.keep_unmade(head, &nothing)?);
        }
        if let Some(base) = copy.fork(&copy.base(&request.base)?, head)?
            && !shelf.holds(&base)?
            && let Ok(index) = self.make(Place::Main, &base, now)
        {
            shelf.keep(&index)?;
        }
        match self.make(Place::Request(request.pr.number), head, now) {
            Ok(index) => shelf.keep_head(&index)?,
            Err(why) => shelf.keep_unmade(head, &why)?,
        }
        Ok(())
    }

    /// Keeps the traces of each request under review at its head, by the nearest index before it. One that gets none keeps
    /// none of the others back. The heads `without` an index before them are left alone, and those found so join them.
    fn trace(&self, without: &mut BTreeSet<Untraced>) -> Result<(), CallersIndexError> {
        let shelf = self.shelf();
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        if shelf.is_empty()? {
            return Ok(());
        }
        let open: BTreeSet<_> = requests.iter().map(Untraced::of).collect();
        without.retain(|head| open.contains(head));
        let mut due = Vec::new();
        for request in &requests {
            if without.contains(&Untraced::of(request)) {
                continue;
            }
            let traces = TraceShelf::of(&self.duty.state, &request.pr);
            if !traces.holds(&request.head)? {
                due.push((request, traces));
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.duty.mirrors.of(self.repo);
        let bases = due
            .iter()
            .map(|(request, _)| request.base.clone())
            .collect();
        copy.fetch(
            &bases,
            &due.iter().map(|(request, _)| request.pr.number).collect(),
        )?;
        let mut kept = Ok(());
        for (request, traces) in &due {
            match self.trace_one(&shelf, &copy, request, traces) {
                Ok(true) => {}
                Ok(false) => drop(without.insert(Untraced::of(request))),
                Err(error) => kept = kept.and(Err(error)),
            }
        }
        kept
    }

    /// Keeps the traces of `request`; says whether an index stands before it.
    fn trace_one(
        &self,
        shelf: &Shelf,
        copy: &Mirror<'_>,
        request: &UnderReview,
        kept: &TraceShelf,
    ) -> Result<bool, CallersIndexError> {
        let head = request.head.clone();
        let Some(base) = copy.fork(&copy.base(&request.base)?, &head)? else {
            return Ok(false);
        };
        let clone = copy.git_dir();
        let asked = Asked { clone, base, head };
        let traces = shelf.traces(&asked, &System::default())?;
        if let Some(traces) = &traces {
            kept.keep(traces)?;
        }
        Ok(traces.is_some())
    }
}
