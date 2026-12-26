//! The index of who calls whom at the newest state of main and at the head of each request under review, which a workflow
//! of the repository makes and `co callers of` answers from.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_callers::{Asked, Index, Shelf, ShelfError, TraceShelf};
use co_core::{PullRequestRef, Repo, RunRef, Sha, System, Whole as _};
use co_github::{Conclusion, GitHub, GitHubError, Mirror, Mirrors, WorkflowRun};
use jiff::Timestamp;
use thiserror::Error;

use crate::duty::{Duty, News, Tell};
use crate::event::GitHubEvent;
use crate::hook::Kind;
use crate::prs::Hears;
use crate::standings::OpenRequests;

/// The file of the workflow that makes it.
const WORKFLOW: &str = "callers.yml";
/// How often its runs are read though nobody told of one.
const EVERY: Duration = Duration::from_secs(15 * 60);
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
}

/// Tells the requests under review.
pub trait Reviewed: Send + Sync {
    /// Each open request of `repo` that is no draft and whose branch is the repository's own; none while they are not
    /// known.
    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>>;
}

impl Reviewed for OpenRequests {
    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        self.told().under_review(repo)
    }
}

/// What tells the duty of a run of the workflow that ended.
pub struct IndexNews(SyncSender<()>);

/// Where the duty hears it.
#[derive(Clone)]
pub struct IndexHeard(Arc<Mutex<Option<Receiver<()>>>>);

impl IndexNews {
    /// What hears, and what the duty takes from it.
    pub fn of() -> (IndexNews, IndexHeard) {
        // One place: news that waits already covers the next.
        let (bell, rung) = mpsc::sync_channel(1);
        (IndexNews(bell), IndexHeard(Arc::new(Mutex::new(Some(rung)))))
    }
}

impl Hears for IndexNews {
    fn hear(&self, event: &GitHubEvent) {
        if event.kind == Kind::WorkflowRun && !event.going && event.workflow.as_deref() == Some(WORKFLOW) {
            // Full or closed: a look is due already, or nobody looks.
            let _ = self.0.try_send(());
        }
    }
}

/// The duty: it keeps the index of the newest run on main that passed, and of each head under review.
pub struct CallersIndex<G> {
    /// Tells the runs and gives their files.
    pub github: Arc<G>,
    /// The repository.
    pub repo: Repo,
    /// The folder below which the indexes and the traces are kept.
    pub state: PathBuf,
    /// The copies that tell what a request changes. Nobody else fetches into them.
    pub mirrors: Mirrors,
    /// Tells whose branches have one.
    pub reviewed: Arc<dyn Reviewed>,
    /// What tells of a run that ended.
    pub heard: IndexHeard,
}

/// Why no index came.
#[derive(Debug, Error)]
pub enum CallersIndexError {
    /// GitHub did not tell the runs, give the file or let the commits be fetched.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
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
    type Told = ();
    type Error = CallersIndexError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let bell = self.heard.0.lock().whole().take();
        Ok(bell.map(|bell| Box::new(bell) as Box<dyn News>))
    }

    /// One index that does not come keeps none of the others back.
    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, CallersIndexError> {
        let mut kept = self.keep_main();
        let Some(requests) = self.reviewed.under_review(&self.repo) else {
            return kept.map(|()| Vec::new());
        };
        let heads: BTreeSet<Sha> = requests.iter().map(|request| request.head.clone()).collect();
        self.shelf().keep_branches(&heads)?;
        let missing = self.missing(heads)?;
        if !missing.is_empty() {
            for run in self.passed("pull_request", None)? {
                if missing.contains(&run.head) && !self.shelf().holds(&run.head)? {
                    kept = kept.and(self.keep_branch(&run));
                }
            }
        }
        kept.and(self.trace(&requests)).map(|()| Vec::new())
    }
}

impl<G: GitHub> CallersIndex<G> {
    fn shelf(&self) -> Shelf {
        Shelf::of(&self.state, &self.repo)
    }

    /// Keeps the traces of each of `requests` at a head that has its own index. One that gets none keeps none of the
    /// others back.
    fn trace(&self, requests: &[UnderReview]) -> Result<(), CallersIndexError> {
        let shelf = self.shelf();
        let mut due = Vec::new();
        for request in requests {
            let traces = TraceShelf::of(&self.state, &request.pr);
            if shelf.holds(&request.head)? && !traces.holds(&request.head)? {
                due.push((request, traces));
            }
        }
        if due.is_empty() {
            return Ok(());
        }
        let copy = self.mirrors.of(&self.repo);
        let bases = due.iter().map(|(request, _)| request.base.clone()).collect();
        copy.fetch(&bases, &due.iter().map(|(request, _)| request.pr.number).collect())?;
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

    fn keep_main(&self) -> Result<(), CallersIndexError> {
        if let Some(newest) = self.passed("push", Some("main"))?.first()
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

    /// The runs of the workflow that `event` started and that passed, the newest first; none where the repository has no
    /// such workflow.
    fn passed(&self, event: &str, branch: Option<&str>) -> Result<Vec<WorkflowRun>, GitHubError> {
        let mut runs = match self.github.runs(&self.repo, WORKFLOW, event, branch) {
            Err(error @ GitHubError::Failed { .. }) if error.answered() => {
                tracing::info!(repo = %self.repo, %error, "no workflow makes an index of callers");
                return Ok(Vec::new());
            }
            runs => runs?,
        };
        runs.retain(|run| run.conclusion == Some(Conclusion::Success));
        runs.sort_by_key(|run| Reverse(run.id));
        Ok(runs)
    }

    /// The index that `made` has made of its commit.
    fn index(&self, made: &WorkflowRun) -> Result<Index, CallersIndexError> {
        let run = RunRef {
            repo: self.repo.clone(),
            id: made.id,
        };
        let text = self.github.run_file(&run, &format!("callers-{}", made.head), MOST)?;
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
