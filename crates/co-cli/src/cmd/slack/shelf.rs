//! What the application answers from, gathered from the sources that its settings list.

use std::{
    cmp::Reverse,
    collections::BTreeSet,
    panic,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock,
    Env,
    Refusal,
    Repo,
    Sha,
    Whole as _,
    daemon::Serves,
};
use co_github::{
    Beside as _,
    Conclusion,
    GitHub,
    GitHubError,
    Mirrors,
};
use co_reader::{
    Files,
    LiveBy,
    Page,
    ReadVersion,
    Request,
    Shelf,
    SlackLevel,
    SlackRevision,
    SlackSource,
};
use co_slack::{
    ShelfRoute,
    SlackSettings,
};
use jiff::Timestamp;

use super::merged::Merged;
use crate::main_head::MainHead;

/// The folder of the pages written for telling.
const TOLD: &str = "told/";
/// How old a whole shelf may be.
pub const PERIOD: Duration = Duration::from_secs(300);
/// How old a shelf may be that lacks a source.
pub const LACKING: Duration = Duration::from_secs(60);

/// Who writes pages for the shelf.
pub trait Pages: Send + Sync {
    /// Its pages as they are now.
    fn pages(&self) -> Result<Vec<Page>, Refusal>;
}

/// The pages written for telling, as origin's main holds them.
pub struct ToldPages {
    /// What git is asked with.
    pub env: Env,
    /// The main checkout.
    pub main: PathBuf,
}

impl Pages for ToldPages {
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        let head = MainHead::of(&self.env, &self.main);
        let commit = head.pin()?;
        let names = head.files(&commit, TOLD)?;
        let page = |name: String| {
            Ok(Page {
                text: head.file(&commit, &name)?,
                name,
                level: SlackLevel::Company,
            })
        };
        names.into_iter().map(page).collect()
    }
}

/// Where the shelf is gathered from.
pub struct ShelfSources<G> {
    /// The copies of the listed repositories. Nobody signs in to fetch them, so one that is private, and not listed as
    /// such, stays out.
    pub copies: Mirrors,
    /// The copies of those listed as private, in the same folder.
    pub signed: Mirrors,
    /// What tells of their pull requests.
    pub github: Arc<G>,
    /// Who writes its pages.
    pub pages: Vec<Arc<dyn Pages>>,
}

/// A repository's files and pull requests.
struct Stock {
    git_dir: PathBuf,
    commit: Sha,
    version: ReadVersion,
    requests: Vec<Request>,
}

/// Why a source stays out.
#[derive(Debug, thiserror::Error)]
enum Unread {
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// No run of the workflow that brings it to its users succeeded, among the newest.
    #[error("what is live is not known: none of the newest runs of {0} succeeded")]
    NeverLive(String),
    /// What is live never stood on its main branch.
    #[error("its live commit {live} is not on {main}")]
    Elsewhere { live: Sha, main: String },
}

/// A shelf, and whether each source it names could be read.
struct Gathered {
    shelf: Shelf,
    whole: bool,
}

impl<G: GitHub + Send + Sync> ShelfSources<G> {
    /// What `listed` opens. What can't be read stays out.
    fn gather(&self, listed: &[SlackSource]) -> Gathered {
        let stocks: Vec<Option<Stock>> = thread::scope(|scope| {
            let reading: Vec<_> = listed
                .iter()
                .map(|source| scope.beside(move || self.stock(source)))
                .collect();
            let read = listed.iter().zip(reading).map(|(source, reading)| {
                let stock = reading
                    .join()
                    .unwrap_or_else(|panicked| panic::resume_unwind(panicked));
                let repo = &source.repository;
                stock
                    .inspect_err(
                        |error| tracing::warn!(%repo, %error, "slack: a source stays out"),
                    )
                    .ok()
            });
            read.collect()
        });
        let pages: Vec<Option<Vec<Page>>> = self
            .pages
            .iter()
            .map(|writer| {
                let pages = writer.pages();
                pages
                    .inspect_err(|error| tracing::warn!(%error, "slack: pages stay out"))
                    .ok()
            })
            .collect();
        let whole =
            stocks.iter().all(Option::is_some) && pages.iter().all(Option::is_some);
        let mut shelf = Shelf {
            pages: pages.into_iter().flatten().flatten().collect(),
            ..Shelf::default()
        };
        for (source, stock) in listed.iter().zip(stocks) {
            let repository = &source.repository;
            let Some(stock) = stock else {
                let out = source.open.iter();
                shelf
                    .out
                    .extend(out.map(|open| (repository.clone(), open.level)));
                continue;
            };
            shelf.files.extend(source.open.iter().map(|open| Files {
                repository: repository.clone(),
                open: open.clone(),
                version: stock.version.clone(),
                git_dir: stock.git_dir.clone(),
                commit: stock.commit.clone(),
            }));
            shelf.requests.extend(stock.requests);
        }
        shelf.requests.sort_by_key(|request| Reverse(request.since));
        Gathered { shelf, whole }
    }

    /// The files of `source`'s repository at the version it names and, where it tells of them, the requests that the
    /// repository's own people opened.
    fn stock(&self, source: &SlackSource) -> Result<Stock, Unread> {
        let repo = &source.repository;
        let main = self.github.repo_default_branch(repo)?;
        let copies = match source.private {
            true => &self.signed,
            false => &self.copies,
        };
        let copy = copies.of(repo);
        copy.fetch(&BTreeSet::from([main.clone()]), &BTreeSet::new())?;
        let tip = copy.base(&main)?;
        let (commit, version) = match &source.at {
            SlackRevision::Main => (tip, ReadVersion::Main),
            SlackRevision::Live(by) => {
                let (live, version) = self.live(repo, by, &main)?;
                if copy.holds(&tip, &live)? != Some(true) {
                    return Err(Unread::Elsewhere { live, main });
                }
                (live, version)
            }
        };
        let newest = if source.open.iter().any(|open| open.requests) {
            self.github.newest(repo)?
        } else {
            Vec::new()
        };
        let requests = newest.into_iter().filter(|one| one.opened_inside());
        Ok(Stock {
            git_dir: copy.git_dir().to_owned(),
            commit,
            version,
            requests: requests
                .map(|one| Request {
                    link: one.pr,
                    title: one.title,
                    state: one.state,
                    since: one.since,
                })
                .collect(),
        })
    }

    /// The commit of `repo` that its users have: that of the last run of `by` on `main` that succeeded. A later run may
    /// have deployed before it failed, and GitHub lists one that runs again without its earlier success.
    fn live(
        &self,
        repo: &Repo,
        by: &LiveBy,
        main: &str,
    ) -> Result<(Sha, ReadVersion), Unread> {
        let runs = self
            .github
            .runs(repo, &by.workflow, &by.event, Some(main))?;
        let deployed = runs
            .iter()
            .filter(|run| run.conclusion == Some(Conclusion::Success))
            .max_by_key(|run| run.started);
        let run = deployed.ok_or_else(|| Unread::NeverLive(by.workflow.clone()))?;
        let version = ReadVersion::Live {
            deployed: run.changed,
            unsettled: runs.iter().any(|later| later.started > run.started),
        };
        Ok((run.head.clone(), version))
    }
}

/// Tells the application what it answers from.
pub struct TellsShelf<G> {
    settings: Arc<Merged<SlackSettings>>,
    sources: ShelfSources<G>,
    /// Who writes the pages that no ask may find old, such as of a task that is kept back since.
    fresh: Arc<dyn Pages>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// Held while it gathers, so two asks at once gather once.
    kept: Mutex<Option<Kept>>,
}

/// The last shelf.
struct Kept {
    /// The commit of the settings that list its sources.
    commit: String,
    gathered: Timestamp,
    /// How long it stands.
    stands: Duration,
    shelf: Shelf,
}

impl<G> TellsShelf<G> {
    /// The shelf of the sources that `settings` list, with the pages that `fresh` writes at each ask.
    pub fn of(
        settings: Arc<Merged<SlackSettings>>,
        sources: ShelfSources<G>,
        fresh: Arc<dyn Pages>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> TellsShelf<G> {
        TellsShelf {
            settings,
            sources,
            fresh,
            clock,
            kept: Mutex::default(),
        }
    }
}

impl<G: GitHub + Send + Sync> TellsShelf<G> {
    /// The last shelf while its settings stand and it is younger than [`PERIOD`], or than [`LACKING`], else one gathered
    /// now.
    fn gathered(&self) -> Result<Shelf, Refusal> {
        let settings = self.settings.now()?;
        let mut kept = self.kept.lock().whole();
        let now = self.clock.now();
        let stands = |kept: &&Kept| {
            kept.commit == settings.commit
                && now.duration_since(kept.gathered).unsigned_abs() < kept.stands
        };
        if let Some(kept) = kept.as_ref().filter(stands) {
            return Ok(kept.shelf.clone());
        }
        let Gathered { shelf, whole } = self.sources.gather(&settings.value.sources);
        *kept = Some(Kept {
            commit: settings.commit,
            gathered: now,
            stands: if whole { PERIOD } else { LACKING },
            shelf: shelf.clone(),
        });
        Ok(shelf)
    }
}

impl<G: GitHub + Send + Sync> Serves for TellsShelf<G> {
    type Route = ShelfRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Shelf, Refusal> {
        let mut shelf = self.gathered()?;
        match self.fresh.pages() {
            Ok(pages) => shelf.pages.extend(pages),
            Err(error) => tracing::warn!(%error, "slack: the tasks stay out"),
        }
        Ok(shelf)
    }
}
