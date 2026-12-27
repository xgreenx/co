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
    slice,
    sync::{
        Arc,
        Mutex,
    },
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
    Login,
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
    state::{
        StateError,
        StateFile,
    },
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
/// How many builds of strangers' heads begin in a day.
const A_DAY: usize = 8;
/// How many of those are of one author.
const OF_ONE: usize = 3;
/// How long one counts.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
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
    /// Who opened it.
    pub opener: Login,
    /// Whether it is a draft.
    pub draft: bool,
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
}

/// The folder that a build goes on in: each holds what the last build there left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// That of the main branch.
    Main,
    /// That of the open request of this number, which begins as a copy of main's.
    Request(u64),
    /// The same of a stranger's request, made anew for each build. Nothing that its code says is told in its words.
    Stranger(u64),
}

/// Who waits for a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Nobody: it goes behind all else on this machine.
    AtLeisure,
    /// The author of a request.
    Awaited,
}

/// Makes the index of a commit on this machine.
pub trait Compiles: Send {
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
}

/// The builds of strangers' heads that began in the last day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Begun(Vec<(Login, Timestamp)>);

impl Begun {
    /// Those that still count at `now`.
    fn at(mut self, now: Timestamp) -> Begun {
        self.0.retain(|(_, at)| *at + DAY > now);
        self
    }

    fn of(&self, author: &Login) -> usize {
        self.0.iter().filter(|(by, _)| by == author).count()
    }

    /// Whether one more of `author` may begin.
    fn allows(&self, author: &Login) -> bool {
        self.0.len() < A_DAY && self.of(author) < OF_ONE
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
    /// The count of the builds of strangers' heads was not read or kept.
    #[error(transparent)]
    Begun(#[from] StateError),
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
        let mut kept = self.fetch_beside(now);
        let projects = Projects::of(&self.build)?;
        for repo in &repos {
            kept = kept.and(self.keep(repo, &projects, now));
            if projects.of_repo(repo).next().is_some() {
                kept = kept.and(self.watched(repo).build_heads(now));
            }
            kept = kept.and(self.watched(repo).trace());
        }
        kept.and(self.build_stranger_s(&repos, &projects, now))
            .map(|()| Vec::new())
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
            let main = MainBranch::Unread(NOT_OURS.to_owned());
            return Ok(self.watched(repo).shelf().keep_main(&main)?);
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
        let at = (Place::Main, Pace::AtLeisure);
        let watched = self.watched(repo);
        watched.build(at, &watched.shelf(), (&newest, None), now)
    }

    /// Builds the head of one stranger's request of `repos` that is due, once all else is, behind the queue as main waits: of
    /// the author with the fewest builds in the last day, where that allows one more. The rest wait for later passes.
    fn build_stranger_s(
        &mut self,
        repos: &BTreeSet<Repo>,
        projects: &Projects,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let file = self.state.join("strangers-built.json");
        let mut file = StateFile::<Begun>::open(file)?;
        let mut begun = file.state().clone().at(now);
        let mut due = Vec::new();
        for repo in repos {
            if projects.of_repo(repo).next().is_some() && self.mains.contains_key(repo) {
                due.extend(self.watched(repo).due_heads(false, now)?);
            }
        }
        due.retain(|request| begun.allows(&request.opener));
        let Some(next) = due
            .into_iter()
            .min_by_key(|request| (begun.of(&request.opener), request.pr.clone()))
        else {
            self.stranger_waits = None;
            return Ok(());
        };
        let since = *self.stranger_waits.get_or_insert(now);
        if self.compiler.is_busy() && since + WAITS > now {
            return Ok(());
        }
        self.stranger_waits = None;
        begun.0.push((next.opener.clone(), now));
        // Before the build, so that one which ends this program counts too.
        file.save(&begun)?;
        let watched = self.watched(&next.pr.repo);
        watched.build_due(slice::from_ref(&next), now)?;
        watched.trace()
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
    /// compared with.
    fn build(
        &self,
        at: (Place, Pace),
        shelf: &Shelf,
        (commit, base): (&Sha, Option<&Sha>),
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let is_stranger_s = matches!(at.0, Place::Stranger(_));
        let copy = Mirrors::git_dir(&self.duty.mirrors.folder, self.repo);
        match self.duty.compiler.index(self.repo, at, &copy, commit) {
            Ok(index) => shelf.keep(&index, base)?,
            Err(why) => {
                tracing::warn!(repo = %self.repo, ?at, %commit, %why, "no index of callers");
                let why = match why {
                    Unmade::ByCommit(why) => NoIndex::Never(Why::Hindered(why)),
                    // A stranger's head is built once.
                    Unmade::ForNow(why) if is_stranger_s => {
                        NoIndex::Never(Why::Hindered(why))
                    }
                    Unmade::ForNow(why) => NoIndex::NotNow {
                        why,
                        again: now + AGAIN,
                    },
                };
                shelf.keep_none(commit, base, why)?;
            }
        }
        Ok(())
    }

    /// Reads the head of each open request of ours. The author waits for it, so no run of the queue goes first.
    fn build_heads(&self, now: Timestamp) -> Result<(), CallersIndexError> {
        let shelf = self.shelf();
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return Ok(());
        };
        let (ours, strangers): (Vec<_>, Vec<_>) =
            requests.iter().partition(|request| request.ours);
        shelf.keep_only(
            &ours.iter().map(|one| one.head.clone()).collect(),
            &strangers
                .iter()
                .map(|one| (one.pr.number, one.head.clone()))
                .collect(),
        )?;
        self.build_due(&self.due_heads(true, now)?, now)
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

    /// Reads the head of each of `due`, and before it the commit of main where its branch began: what the head brings is
    /// told by the two. Until the main branch has a name none is read.
    fn build_due(
        &self,
        due: &[UnderReview],
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let Some(main) = self.duty.mains.get(self.repo) else {
            return Ok(());
        };
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.duty.mirrors.of(self.repo);
        copy.fetch(
            &due.iter()
                .map(|request| &request.base)
                .chain([&main.name])
                .cloned()
                .collect(),
            &due.iter().map(|request| request.pr.number).collect(),
        )?;
        let main = copy.base(&main.name)?;
        let mut kept = Ok(());
        for request in due {
            kept = kept.and(self.build_head((&copy, &main), request, now));
        }
        kept
    }

    /// The same for `request` alone, whose commits `copy` holds, with the newest of `main`. Where a branch
    /// begins at a commit of another one, it is compared with the last one of main before that.
    fn build_head(
        &self,
        (copy, main): (&Mirror<'_>, &Sha),
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let head = &request.head;
        let base = match copy.fork(&copy.base(&request.base)?, head)? {
            Some(began) => copy.fork(main, &began)?,
            None => None,
        };
        let shelf = self.shelf_of(request);
        if let Some(nothing) = Watched::<G>::nothing(copy, head) {
            return Ok(shelf.keep_none(head, base.as_ref(), nothing)?);
        }
        let (place, pace): (fn(u64) -> Place, _) = match request.ours {
            true => (Place::Request, Pace::Awaited),
            false => (Place::Stranger, Pace::AtLeisure),
        };
        let bases = self.shelf();
        if let Some(base) = &base
            && Watched::<G>::is_due(&bases, base, now)?
        {
            match Watched::<G>::nothing(copy, base) {
                Some(nothing) => bases.keep_none(base, None, nothing)?,
                None => {
                    let at = (Place::Main, pace);
                    self.build(at, &bases, (base, None), now)?;
                }
            }
        }
        if !Watched::<G>::is_due(&shelf, head, now)? {
            return Ok(());
        }
        let at = (place(request.pr.number), pace);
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
        copy.fetch(
            &due.iter()
                .map(|(request, _)| request.base.clone())
                .collect(),
            &due.iter().map(|(request, _)| request.pr.number).collect(),
        )?;
        let mut kept = Ok(());
        for (request, traces) in &due {
            kept = kept.and(self.trace_one(&copy, request, traces));
        }
        kept
    }

    /// Keeps the traces of `request`; none where its branch shares no commit with its base.
    fn trace_one(
        &self,
        copy: &Mirror<'_>,
        request: &UnderReview,
        kept: &TraceShelf,
    ) -> Result<(), CallersIndexError> {
        let head = request.head.clone();
        let Some(base) = copy.fork(&copy.base(&request.base)?, &head)? else {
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
