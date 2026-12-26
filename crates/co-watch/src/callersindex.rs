//! The index of who calls whom at the newest state of main and at the head of each request under review, which a workflow
//! of the repository makes and `co callers of` answers from.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_callers::{
    Asked,
    Index,
    Shelf,
    ShelfError,
    TraceShelf,
};
use co_core::{
    Build,
    ConfigError,
    PullRequestRef,
    Repo,
    RunRef,
    Sha,
    System,
    Whole as _,
};
use co_github::{
    Conclusion,
    GitHub,
    GitHubError,
    Mirror,
    Mirrors,
    WorkflowRun,
};
use co_ledger::Projects;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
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

/// The file of the workflow that makes it.
const WORKFLOW: &str = "callers.yml";
/// How often its runs are read though nobody told of one.
const EVERY: Duration = Duration::from_secs(15 * 60);
/// How long the newest commit of a repository beside stands without a push: a sample that repairs one nobody told of.
const STANDS: Duration = Duration::from_secs(24 * 60 * 60);
/// The most bytes that an index may have.
const MOST: u64 = 64 * 1024 * 1024;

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
}

/// Tells the requests under review.
pub trait Reviewed: Send + Sync {
    /// Each repository that may have one.
    fn repositories(&self) -> BTreeSet<Repo>;

    /// Each open request of `repo` that is no draft and whose branch is the repository's own; none while they are not
    /// known.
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

/// What tells the duty of a run of the workflow that ended.
pub struct IndexNews {
    bell: Bell,
    /// The repositories of those runs.
    of: Arc<Mutex<BTreeSet<Repo>>>,
    pushed: Arc<Mutex<BTreeSet<(Repo, String)>>>,
}

/// Where the duty hears it.
#[derive(Clone)]
pub struct IndexHeard {
    rung: BellNews,
    /// The repositories whose runs ended since the last look, and those at which that look failed.
    of: Arc<Mutex<BTreeSet<Repo>>>,
    /// The branches pushed to since the last look.
    pushed: Arc<Mutex<BTreeSet<(Repo, String)>>>,
}

impl IndexNews {
    /// What hears, and what the duty takes from it.
    pub fn of() -> (IndexNews, IndexHeard) {
        let (bell, rung) = Bell::hung();
        let (of, pushed) = (Arc::new(Mutex::default()), Arc::new(Mutex::default()));
        let heard = IndexHeard {
            rung,
            of: Arc::clone(&of),
            pushed: Arc::clone(&pushed),
        };
        (IndexNews { bell, of, pushed }, heard)
    }
}

impl Hears for IndexNews {
    fn hear(&self, event: &GitHubEvent) {
        if event.kind == Kind::WorkflowRun
            && !event.going
            && event.workflow.as_deref() == Some(WORKFLOW)
        {
            self.of.lock().whole().insert(event.repo.clone());
            self.bell.ring();
        }
        // The next look is soon enough.
        if let (Kind::Push, Some(branch)) = (event.kind, &event.branch) {
            self.pushed
                .lock()
                .whole()
                .insert((event.repo.clone(), branch.clone()));
        }
    }
}

/// The duty: it keeps the index of the newest run on the main branch that passed, and of each head under review, for
/// each repository that has the workflow.
pub struct CallersIndex<G> {
    /// Tells the runs and gives their files.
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
    /// Tells whose branches have one.
    pub reviewed: Arc<dyn Reviewed>,
    /// What tells of a run that ended.
    pub heard: IndexHeard,
    /// The main branch of each repository that has the workflow, as GitHub told it since the start.
    pub mains: BTreeMap<Repo, String>,
    /// When it last looked at every repository.
    pub looked: Option<Timestamp>,
    /// What the last pass knew at its end, since the record takes nothing from one that failed; none before the first.
    pub without: Option<Without>,
}

/// The repositories without the workflow, as GitHub said. One is asked about again once a run of it is heard of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Without(pub BTreeSet<Repo>);

/// The newest commit of a repository beside one under review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newest {
    /// The branch it is of, the repository's main one.
    pub main: String,
    /// When it came.
    pub came: Timestamp,
}

/// The indexes of one repository.
struct Watched<'d, G> {
    duty: &'d CallersIndex<G>,
    repo: &'d Repo,
}

/// Why no index came.
#[derive(Debug, Error)]
pub enum CallersIndexError {
    /// GitHub did not tell the runs, give the file or let the commits be fetched.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The projects do not read.
    #[error(transparent)]
    Projects(#[from] ConfigError),
    /// The index was not kept.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
    /// The run's file is no index of its commit.
    #[error("the file of {run} is no index of {head}: {why}")]
    Other {
        /// The run.
        run: RunRef,
        /// Its commit.
        head: Sha,
        /// What it is.
        why: String,
    },
}

impl<G: GitHub + Send + Sync + 'static> Duty for CallersIndex<G> {
    const NAME: &'static str = "callers-index";
    const EVERY: Duration = EVERY;
    type Told = Without;
    type Error = CallersIndexError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.heard.rung.taken())
    }

    /// It looks at the repositories whose runs ended, and at all of them once in [`EVERY`]. One index that does not come
    /// keeps none of the others back.
    fn pass(
        &mut self,
        told: &mut Without,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CallersIndexError> {
        if let Some(without) = self.without.take() {
            *told = without;
        }
        let mut repos = mem::take(&mut *self.heard.of.lock().whole());
        told.0.retain(|repo| !repos.contains(repo));
        if self.looked.is_none_or(|at| at + EVERY <= now) {
            let reviewed = self.reviewed.repositories();
            // None are known for some moments after a start.
            if !reviewed.is_empty() {
                self.looked = Some(now);
            }
            repos.extend(reviewed);
            repos.extend(self.mains.keys().cloned());
        }
        let mut kept = Ok(());
        for repo in repos.difference(&told.0.clone()) {
            match self.keep(repo) {
                Ok(true) => {}
                Ok(false) => {
                    told.0.insert(repo.clone());
                }
                Err(error) => {
                    self.heard.of.lock().whole().insert(repo.clone());
                    kept = kept.and(Err(error));
                }
            }
        }
        self.without = Some(told.clone());
        kept.and(self.fetch_beside(now)).map(|()| Vec::new())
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

    /// Keeps what is due of `repo`; false where it has no such workflow.
    fn keep(&mut self, repo: &Repo) -> Result<bool, CallersIndexError> {
        let main = match self.mains.get(repo) {
            Some(main) => main.clone(),
            None => self.github.repo_default_branch(repo)?,
        };
        let Some(runs) = self.watched(repo).passed("push", Some(&main))? else {
            self.mains.remove(repo);
            return Ok(false);
        };
        self.mains.insert(repo.clone(), main);
        self.watched(repo).pass(&runs)?;
        Ok(true)
    }

    fn watched<'d>(&'d self, repo: &'d Repo) -> Watched<'d, G> {
        Watched { duty: self, repo }
    }
}

impl<G: GitHub> Watched<'_, G> {
    /// Keeps what is due, where `main` are the runs on the main branch that passed.
    fn pass(&self, main: &[WorkflowRun]) -> Result<(), CallersIndexError> {
        let mut kept = self.keep_main(main);
        let Some(requests) = self.duty.reviewed.under_review(self.repo) else {
            return kept;
        };
        let heads: BTreeSet<Sha> = requests
            .iter()
            .map(|request| request.head.clone())
            .collect();
        self.shelf().keep_branches(&heads)?;
        let missing = self.missing(heads)?;
        if !missing.is_empty() {
            for run in self.passed("pull_request", None)?.into_iter().flatten() {
                if missing.contains(&run.head) && !self.shelf().holds(&run.head)? {
                    kept = kept.and(self.keep_branch(&run));
                }
            }
        }
        kept.and(self.trace(&requests))
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(&self.duty.state, self.repo)
    }

    /// Keeps the traces of each of `requests` at a head that has its own index. One that gets none keeps none of the
    /// others back.
    fn trace(&self, requests: &[UnderReview]) -> Result<(), CallersIndexError> {
        let shelf = self.shelf();
        let mut due = Vec::new();
        for request in requests {
            let traces = TraceShelf::of(&self.duty.state, &request.pr);
            if shelf.holds(&request.head)? && !traces.holds(&request.head)? {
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
            kept = kept.and(self.trace_one(&shelf, &copy, request, traces));
        }
        kept
    }

    fn trace_one(
        &self,
        shelf: &Shelf,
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
        if let Some(traces) = shelf.traces(&asked, &System::default())? {
            kept.keep(&traces)?;
        }
        Ok(())
    }

    fn keep_main(&self, passed: &[WorkflowRun]) -> Result<(), CallersIndexError> {
        if let Some(newest) = passed.first()
            && !self.shelf().holds(&newest.head)?
        {
            self.shelf().keep(&self.index(newest)?)?;
        }
        Ok(())
    }

    fn keep_branch(&self, run: &WorkflowRun) -> Result<(), CallersIndexError> {
        Ok(self.shelf().keep_branch(&self.index(run)?)?)
    }

    /// Those of `heads` that have no index yet.
    fn missing(&self, heads: BTreeSet<Sha>) -> Result<BTreeSet<Sha>, ShelfError> {
        let mut missing = BTreeSet::new();
        for head in heads {
            if !self.shelf().holds(&head)? {
                missing.insert(head);
            }
        }
        Ok(missing)
    }

    /// The runs of the workflow that `event` started from the repository itself and that passed, the newest first; none
    /// where the repository has no such workflow.
    fn passed(
        &self,
        event: &str,
        branch: Option<&str>,
    ) -> Result<Option<Vec<WorkflowRun>>, GitHubError> {
        let mut runs = match self.duty.github.runs(self.repo, WORKFLOW, event, branch) {
            Err(error @ (GitHubError::Failed { .. } | GitHubError::Refused { .. }))
                if error.answered() =>
            {
                tracing::info!(repo = %self.repo, %error, "no workflow makes an index of callers");
                return Ok(None);
            }
            runs => runs?,
        };
        // A fork's request can have the same head.
        runs.retain(|run| {
            run.conclusion == Some(Conclusion::Success)
                && run.head_repo == self.repo.as_str()
        });
        runs.sort_by_key(|run| Reverse(run.id));
        Ok(Some(runs))
    }

    /// The index that `made` has made of its commit.
    fn index(&self, made: &WorkflowRun) -> Result<Index, CallersIndexError> {
        let run = RunRef {
            repo: self.repo.clone(),
            id: made.id,
        };
        let text =
            self.duty
                .github
                .run_file(&run, &format!("callers-{}", made.head), MOST)?;
        let why = match Index::read(text.as_bytes()) {
            Ok(index) if *index.commit() == made.head => return Ok(index),
            Ok(index) => format!("it is that of {}", index.commit()),
            Err(error) => error.to_string(),
        };
        Err(CallersIndexError::Other {
            run,
            head: made.head.clone(),
            why,
        })
    }
}
