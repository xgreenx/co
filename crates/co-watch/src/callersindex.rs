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
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Asked,
    Index,
    MainBranch,
    NoIndex,
    Readers,
    Shelf,
    ShelfError,
    TraceShelf,
    Why,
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
    KeptCarry,
    Mirror,
    Mirrors,
    Part,
};
use co_ledger::Projects;
use co_run::{
    Runs,
    RunsError,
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
        news::{
            Bell,
            BellNews,
        },
    },
    event::GitHubEvent,
    hook::Kind,
    mainnames::MainNames,
    prs::Hears,
    standings::OpenRequests,
    state::StateError,
    turns::{
        Head,
        Turns,
        UnderWay,
        Waiting,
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

impl UnderReview {
    /// The indexes below `state` that keep that of its head.
    pub(crate) fn shelf(&self, state: &Path) -> Shelf {
        let shelf = Shelf::of(state, &self.pr.repo);
        match self.ours {
            true => shelf,
            false => shelf.stranger_s(self.pr.number),
        }
    }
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

    /// Removes what the builds left of each repository that `open` does not name, and of each request that it does not. All
    /// of a repository stays whose open requests are not known, which it names with none.
    fn keep_only(&self, open: &BTreeMap<Repo, Option<BTreeSet<u64>>>);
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
/// each repository in work: one with an open request, and one of a project that somebody lately ran something in or pushed to.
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
    /// The queue, whose runs tell where members work.
    pub runs: Runs,
    /// Makes the indexes: one at a time for ourselves, and one for strangers beside it.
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
    /// By one of ours that came. It goes on later.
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
    /// Where the indexes of the main branch's commits are kept.
    bases: Shelf,
}

impl StrangerBuild {
    /// Builds both in the request's own folder, since one of ours may need main's. That the commit it is compared with gives
    /// none is not kept, so that a request of ours tries it.
    fn run(self, now: Timestamp) -> Result<Ended, CallersIndexError> {
        if let Some(base) = self.base.as_ref().filter(|_| self.with_base) {
            let at = (Place::StrangersBase(self.number), Pace::AtLeisure);
            match self.builder.index(at, base) {
                Ok(index) => {
                    let shelf = &self.bases;
                    Built { shelf, now }.keep_index(&index, None)?;
                }
                Err(Unmade::Stopped) => return Ok(Ended::Stopped),
                Err(Unmade::ByCommit(_) | Unmade::ForNow(_)) => {}
            }
        }
        let shelf = self.bases.stranger_s(self.number);
        let at = (Place::Stranger(self.number), Pace::AtLeisure);
        let made = self.builder.index(at, &self.head);
        Built { shelf: &shelf, now }.keep(made, (&self.head, self.base.as_ref()))
    }
}

/// Where the outcome of a build is kept.
struct Built<'s> {
    shelf: &'s Shelf,
    now: Timestamp,
}

impl Built<'_> {
    fn keep_index(
        &self,
        index: &Index,
        base: Option<&Sha>,
    ) -> Result<(), CallersIndexError> {
        let again = index.may_grow().then(|| self.now + AGAIN);
        Ok(self.shelf.keep_until(index, base, again)?)
    }

    /// Keeps what the build of `commit`, compared with `base`, `made`; of one that was stopped nothing. An index that lacks a
    /// part stays where the next try gives none.
    fn keep(
        self,
        made: Result<Index, Unmade>,
        (commit, base): (&Sha, Option<&Sha>),
    ) -> Result<Ended, CallersIndexError> {
        let why = match made {
            Ok(index) => {
                self.keep_index(&index, base)?;
                return Ok(Ended::Answered);
            }
            Err(Unmade::Stopped) => return Ok(Ended::Stopped),
            Err(Unmade::ByCommit(why)) => NoIndex::Never(Why::Hindered(why)),
            Err(Unmade::ForNow(why)) => NoIndex::NotNow {
                why,
                again: self.now + AGAIN,
            },
        };
        if !self.shelf.put_off(commit, base, self.now + AGAIN)? {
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
    /// The next pass fetches again.
    #[error("the copy holds no {1} yet, the head of {0}")]
    NoHead(PullRequestRef, Sha),
    /// The queue did not tell where members work.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// The index was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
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
        let projects = Projects::of(&self.build)?;
        let mut turns = Turns::of(&self.state)?;
        let pushed = mem::take(&mut *self.heard.pushed.lock().whole());
        let mut kept = self.note_work(&mut turns, &pushed, now);
        let repos = self.in_work(&turns, &projects);
        kept = kept.and(self.fetch_beside(&projects, &pushed, now));
        for repo in &repos {
            if projects.of_repo(repo).next().is_some() {
                if self.mains.last(repo).is_none() {
                    kept = kept.and(
                        self.mains
                            .of(repo, &*self.github, now)
                            .map(drop)
                            .map_err(Into::into),
                    );
                }
                kept = kept.and(self.watched(repo).forget());
            }
            kept = kept.and(self.watched(repo).trace());
        }
        let mut tried = BTreeSet::new();
        kept = kept.and(self.build_ours((&mut turns, &mut tried), &projects, now));
        let mut followed: Vec<_> = repos.iter().cloned().collect();
        if !followed.is_empty() {
            turns.lines.cut_mains.keep_only(&followed);
        }
        // Where nobody works, nobody waits.
        followed.sort_by_cached_key(|repo| {
            let cut = turns.lines.cut_mains.place(repo);
            let last = self.last_push(repo).max(turns.lines.worked.last(repo));
            (cut, Reverse(last))
        });
        for repo in followed {
            kept = kept.and(self.keep(&repo, &projects, &mut turns, now));
            // One that came meanwhile waits for no other main branch.
            kept = kept.and(self.build_ours((&mut turns, &mut tried), &projects, now));
        }
        kept.and(self.build_stranger_s(&repos, &projects, now))
            .map(|()| Vec::new())
    }
}

impl<G: GitHub> CallersIndex<G> {
    /// Keeps in `turns` that somebody worked in each repository of `pushed`, and in each that a run was added for.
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
        let read = worked.note_runs(&self.runs, now);
        worked.let_go(now);
        turns.save()?;
        Ok(read?)
    }

    /// The repositories in work: those with an open request, and of `projects` those that `turns` say somebody works in, once
    /// the open requests there are known.
    fn in_work(&self, turns: &Turns, projects: &Projects) -> BTreeSet<Repo> {
        let mut repos = self.reviewed.repositories();
        let worked = CallersIndex::<G>::worked_in(turns, projects)
            .filter(|repo| self.reviewed.under_review(repo).is_some());
        repos.extend(worked.cloned());
        repos
    }

    /// Those of `projects` that `turns` say somebody works in.
    fn worked_in<'t>(
        turns: &'t Turns,
        projects: &'t Projects,
    ) -> impl Iterator<Item = &'t Repo> {
        let worked = turns.lines.worked.repositories();
        worked.filter(|repo| projects.of_repo(repo).next().is_some())
    }

    /// Has what the builds left go of each repository out of work, and of each request that is not open any more.
    fn let_ended_go(&self, turns: &Turns, projects: &Projects) {
        let mut repos = self.reviewed.repositories();
        repos.extend(CallersIndex::<G>::worked_in(turns, projects).cloned());
        let open: BTreeMap<_, Option<BTreeSet<_>>> = repos
            .into_iter()
            .map(|repo| {
                let requests = self.reviewed.under_review(&repo);
                let numbers = requests
                    .map(|open| open.iter().map(|request| request.pr.number).collect());
                (repo, numbers)
            })
            .collect();
        // After a start the requests of none are known, and so neither is which repository is out of work.
        if open.values().any(Option::is_some) {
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
        let main = self.github.repo_default_branch(repo)?;
        self.beside.of(repo).fetch_newest()?;
        Ok(Newest { main, came: now })
    }

    /// Who waits for the index of a head, among the requests of `projects`.
    fn waiting<'w>(&'w self, projects: &'w Projects) -> Waiting<'w> {
        Waiting {
            state: &self.state,
            reviewed: &*self.reviewed,
            projects,
        }
    }

    /// Builds the head of each open request of ours that is due and not among `tried`, in the order that [`Waiting::ours`]
    /// gives before each build: one that comes while another is built has its turn too. What no build needs any more goes
    /// before each as well, since in a busy hour one always comes.
    fn build_ours(
        &self,
        (turns, tried): (&mut Turns, &mut BTreeSet<Head>),
        projects: &Projects,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let mut kept = Ok(());
        loop {
            self.let_ended_go(turns, projects);
            let due = self.waiting(projects).ours(&turns.lines, now)?;
            kept = kept.and(due.read);
            if due.known {
                let waiting: Vec<_> = due.requests.iter().map(Head::of).collect();
                turns.lines.keep_only(&waiting);
            }
            let next = due.requests.iter().find(|one| {
                self.mains.last(&one.pr.repo).is_some() && !tried.contains(&Head::of(one))
            });
            let Some(next) = next else {
                return kept.and(turns.save().map_err(CallersIndexError::from));
            };
            let (repo, head) = (&next.pr.repo, Head::of(next));
            tried.insert(head.clone());
            let tells_time = turns.lines.tells_time(&head);
            turns.lines.under_way = Some(UnderWay {
                repo: repo.clone(),
                head: Some(head),
            });
            kept = kept.and(turns.save().map_err(CallersIndexError::from));
            let watched = self.watched(repo);
            let began = Instant::now();
            kept = kept.and(watched.build_request(next, now));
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
        let main = self.mains.of(repo, &*self.github, now)?;
        let newest = match self.stood(repo, &main) {
            Some(newest) => newest,
            None => {
                // A push while it is fetched may come too late for it.
                let asked = self.carry.now();
                let newest = self.watched(repo).fetch(&main).inspect_err(|_| {
                    // It may have another name by now: the next look asks.
                    self.mains.forget(repo);
                })?;
                self.fetched.insert(repo.clone(), Fetched { main, asked });
                newest
            }
        };
        let Some(newest) = self.watched(repo).due(newest, now)? else {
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
        turns.lines.under_way = Some(UnderWay {
            repo: repo.clone(),
            head: None,
        });
        let saved = turns.save().map_err(CallersIndexError::from);
        let at = (Place::Main, Pace::Awaited);
        let watched = self.watched(repo);
        let built = watched.build(at, &watched.shelf(), (&newest, None), now);
        turns.lines.under_way = None;
        turns.lines.cut_mains.ends(repo);
        saved
            .and(built)
            .and(turns.save().map_err(CallersIndexError::from))
    }

    /// The newest commit of the branch `main` of `repo` in its copy, where no push moved the branch since it was fetched; none
    /// where it is to be fetched, as where the copy let it go.
    fn stood(&self, repo: &Repo, main: &str) -> Option<Sha> {
        let last = self.fetched.get(repo).filter(|last| last.main == main)?;
        self.carry
            .stands(repo, main, last.asked)
            .then(|| self.watched(repo).copy().base(main).ok())?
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
            if projects.of_repo(repo).next().is_some() && self.mains.last(repo).is_some()
            {
                due.extend(self.waiting(projects).heads(repo, false, now)?);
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

    /// The copy that tells what a request of the repository changes.
    fn copy(&self) -> Mirror<'_> {
        self.duty.mirrors.of(self.repo)
    }

    /// Fetches the branch `main` alone: its newest commit.
    fn fetch(&self, main: &str) -> Result<Sha, CallersIndexError> {
        let copy = self.copy();
        copy.fetch(&[main.to_owned()].into(), &BTreeSet::new())?;
        Ok(copy.base(main)?)
    }

    /// `newest`, that of the main branch, where it is to be read. Where nothing can be read there, that is kept, and no build
    /// is due. None is either where no code changed since the last index: the first request with code that is compared with it
    /// has it built.
    fn due(&self, newest: Sha, now: Timestamp) -> Result<Option<Sha>, CallersIndexError> {
        let copy = self.copy();
        let shelf = self.shelf();
        shelf.keep_main(&MainBranch::At(newest.clone()))?;
        if !shelf.is_due(&newest, now)? {
            return Ok(None);
        }
        if let Some(nothing) = Watched::<G>::nothing(&copy, &newest) {
            shelf.keep_none(&newest, None, nothing)?;
            return Ok(None);
        }
        let git = System::default();
        let last = shelf.last_indexed(copy.git_dir(), &newest, &git)?;
        let is_told = match last {
            // One that lacks a part serves until its next try.
            Some(last) => {
                !shelf.is_due(&last, now)?
                    && !Watched::<G>::changes_code(&copy, &shelf, (&last, &newest))?
            }
            None => false,
        };
        Ok((!is_told).then_some(newest))
    }

    /// That `commit` of `copy` holds nothing to read; none where it does. Where git gives no answer, the build says why.
    fn nothing(copy: &Mirror<'_>, commit: &Sha) -> Option<NoIndex> {
        Readers::nothing_at(copy.git_dir(), commit, &System::default())
            .map(NoIndex::Never)
    }

    /// Whether code differs between the two `commits` of `copy`. Where git gives no answer it may, and the build says why.
    fn changes_code(
        copy: &Mirror<'_>,
        shelf: &Shelf,
        (from, to): (&Sha, &Sha),
    ) -> Result<bool, CallersIndexError> {
        let lacks = shelf.note(from)?.is_some_and(|note| note.lacks_part());
        let git = System::default();
        let reads = Readers::any_reads(copy.git_dir(), (from, to), lacks, &git);
        Ok(reads.unwrap_or(true))
    }

    /// Why the head of a request, compared with `base`, is not built: `copy` holds nothing to read there, or the request
    /// changes nothing of it. None where it is built. The index of `base` is on the shelf `bases`.
    fn spared(
        copy: &Mirror<'_>,
        bases: &Shelf,
        head: &Sha,
        base: Option<&Sha>,
    ) -> Result<Option<NoIndex>, CallersIndexError> {
        if let Some(nothing) = Watched::<G>::nothing(copy, head) {
            return Ok(Some(nothing));
        }
        let Some(base) = base else {
            return Ok(None);
        };
        let changes = Watched::<G>::changes_code(copy, bases, (base, head))?;
        Ok((!changes).then_some(NoIndex::Never(Why::Untouched)))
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
        self.duty.stop_stranger_s();
        let made = self.builder().index(at, commit);
        Built { shelf, now }.keep(made, (commit, base)).map(drop)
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

    /// Reads the head of `request`, one of ours, and before it the commit of main where its branch began: what the head
    /// brings is told by the two. The author waits for it, so no run of the queue goes first.
    fn build_request(
        &self,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<(), CallersIndexError> {
        let copy = self.copy();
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
        let Some(main) = self.duty.mains.last(self.repo) else {
            return Ok(None);
        };
        let gone = copy.fetch(
            &[request.base.as_str(), main].map(str::to_owned).into(),
            &[request.pr.number].into(),
        )?;
        let main = copy.base(main)?;
        let base = match gone.contains(&request.base) {
            // A merge deleted it, and what it held is in main.
            true => main.clone(),
            false => copy.base(&request.base)?,
        };
        // GitHub moves the ref of a request a moment after its head can be read.
        if !copy.has(&[&request.head])? {
            return Err(CallersIndexError::NoHead(
                request.pr.clone(),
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

    /// The build of the head of `request`, a stranger's; none where there is nothing to build, which is kept.
    fn stranger_s(
        &self,
        request: &UnderReview,
        now: Timestamp,
    ) -> Result<Option<StrangerBuild>, CallersIndexError> {
        let copy = self.copy();
        let Some(ends) = self.fetched(&copy, request)? else {
            return Ok(None);
        };
        let base = Watched::<G>::compared((&copy, &ends), request)?;
        let shelf = request.shelf(&self.duty.state);
        let bases = self.shelf();
        let why = Watched::<G>::spared(&copy, &bases, &request.head, base.as_ref())?;
        if let Some(why) = why {
            shelf.keep_none(&request.head, None, why)?;
            return Ok(None);
        }
        let with_base = match &base {
            Some(base) => {
                bases.is_base_due(base, now)?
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
        if let Some(why) = Watched::<G>::spared(copy, &shelf, head, base.as_ref())? {
            // It names no base: a head waits for the build of the one it names.
            return Ok(shelf.keep_none(head, None, why)?);
        }
        if let Some(base) = &base
            && shelf.is_base_due(base, now)?
        {
            match Watched::<G>::nothing(copy, base) {
                Some(nothing) => shelf.keep_none(base, None, nothing)?,
                None => {
                    let at = (Place::Main, Pace::Awaited);
                    self.build(at, &shelf, (base, None), now)?;
                }
            }
        }
        if !shelf.is_due(head, now)? {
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
        let bases = due.iter().map(|(request, _)| request.base.as_str());
        let gone = copy.fetch(
            &bases.chain(main).map(str::to_owned).collect(),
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
        let shelf = request.shelf(&self.duty.state);
        if let Some(traces) = shelf.traces(&asked, &System::default())? {
            kept.keep(&traces)?;
        }
        Ok(())
    }
}
