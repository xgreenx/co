//! What the application answers from, gathered from the sources that its settings list.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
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
    GitHub,
    GitHubError,
    Mirrors,
};
use co_reader::{
    Files,
    Page,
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
use co_watch::versions::Versions;
use jiff::Timestamp;

use super::merged::Merged;
use crate::main_head::MainHead;

/// The folder of the pages written for telling.
const TOLD: &str = "told/";
/// The branch of [`SlackRevision::Main`].
const MAIN: &str = "main";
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

/// Which version runs at each of the two places.
impl<G: GitHub + Send + Sync> Pages for Versions<G> {
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        let text = self.document()?.and_then(|document| document.told());
        let page = text.map(|text| Page {
            name: "versions".to_owned(),
            text,
            level: SlackLevel::Company,
        });
        Ok(page.into_iter().collect())
    }
}

/// Where the shelf is gathered from.
pub struct ShelfSources<G> {
    /// The copies of the listed repositories. Nobody signs in to fetch them, so a private one stays out.
    pub copies: Mirrors,
    /// What tells of their pull requests.
    pub github: Arc<G>,
    /// Who writes its pages.
    pub pages: Vec<Arc<dyn Pages>>,
}

/// A repository's files and pull requests.
struct Stock {
    git_dir: PathBuf,
    commit: Sha,
    requests: Vec<Request>,
}

/// A shelf, and whether each source it names could be read.
struct Gathered {
    shelf: Shelf,
    whole: bool,
}

impl<G: GitHub + Send + Sync> ShelfSources<G> {
    /// What `listed` opens. What can't be read stays out.
    fn gather(&self, listed: &[SlackSource]) -> Gathered {
        let (open, live): (Vec<_>, Vec<_>) = listed
            .iter()
            .partition(|source| source.at == SlackRevision::Main);
        for source in live {
            tracing::warn!(repository = %source.repository, "slack: a live version is not read yet; it stays out");
        }
        let mut wanted: BTreeMap<&Repo, bool> = BTreeMap::new();
        for source in &open {
            *wanted.entry(&source.repository).or_default() |= source.requests;
        }
        let stocks: BTreeMap<&Repo, Stock> = thread::scope(|scope| {
            let read = |(repo, requests)| {
                (repo, scope.beside(move || self.stock(repo, requests)))
            };
            let reading: Vec<_> = wanted
                .iter()
                .map(|(repo, requests)| read((*repo, *requests)))
                .collect();
            let read = reading.into_iter().filter_map(|(repo, reading)| {
                let stock = reading
                    .join()
                    .unwrap_or_else(|panicked| panic::resume_unwind(panicked));
                let stock = stock.inspect_err(
                    |error| tracing::warn!(%repo, %error, "slack: a source stays out"),
                );
                Some((repo, stock.ok()?))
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
        let whole = stocks.len() == wanted.len() && pages.iter().all(Option::is_some);
        let files = open.into_iter().filter_map(|source| {
            let stock = stocks.get(&source.repository)?;
            Some(Files {
                source: source.clone(),
                git_dir: stock.git_dir.clone(),
                commit: stock.commit.clone(),
            })
        });
        let files = files.collect();
        let mut requests: Vec<Request> = stocks
            .into_values()
            .flat_map(|stock| stock.requests)
            .collect();
        requests.sort_by_key(|request| Reverse(request.since));
        Gathered {
            shelf: Shelf {
                files,
                requests,
                pages: pages.into_iter().flatten().flatten().collect(),
            },
            whole,
        }
    }

    /// The files of `repo`'s main branch and, where it tells of them, the requests its own people opened.
    fn stock(&self, repo: &Repo, requests: bool) -> Result<Stock, GitHubError> {
        let copy = self.copies.of(repo);
        copy.fetch(&BTreeSet::from([MAIN.to_owned()]), &BTreeSet::new())?;
        let newest = if requests {
            self.github.newest(repo)?
        } else {
            Vec::new()
        };
        let requests = newest.into_iter().filter(|one| one.opened_inside());
        Ok(Stock {
            git_dir: copy.git_dir().to_owned(),
            commit: copy.base(MAIN)?,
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
