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
    HttpsAddress,
    Refusal,
    Sha,
    Whole as _,
    daemon::Serves,
};
use co_github::{
    Beside as _,
    GitHub,
    GitHubError,
    Mirror,
    Mirrors,
};
use co_reader::{
    Files,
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

use super::{
    merged::Merged,
    site::{
        SiteUnread,
        Sites,
    },
};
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
    /// What reads the sites that say which commit is live.
    pub sites: Sites,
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
    #[error(transparent)]
    Site(#[from] SiteUnread),
    /// Its settings say that it is read as it is live, and not where that is told.
    #[error(
        "which commit is live is not known: write its site, `at = {{ live = {{ site = \"https://example.com\" }} }}`, and take \
         out `requests = true`: a source that is read as it is live can't tell of its pull requests"
    )]
    NoSite,
    /// No commit that the site names stands on its main branch, or more than one does.
    #[error(
        "which commit is live is not known: {site} names {held} that stand on {main}"
    )]
    Unsaid {
        site: HttpsAddress,
        held: usize,
        main: String,
    },
}

/// A shelf, and whether each source it names could be read.
struct Gathered {
    shelf: Shelf,
    whole: bool,
}

impl<G: GitHub + Send + Sync> ShelfSources<G> {
    /// What `listed` opens. What can't be read stays out.
    fn gather(&self, listed: &[SlackSource]) -> Gathered {
        let stocks: Vec<Result<Stock, Unread>> = thread::scope(|scope| {
            let reading: Vec<_> = listed
                .iter()
                .map(|source| scope.beside(move || self.stock(source)))
                .collect();
            let read = listed.iter().zip(reading).map(|(source, reading)| {
                let stock = reading
                    .join()
                    .unwrap_or_else(|panicked| panic::resume_unwind(panicked));
                let repo = &source.repository;
                stock.inspect_err(
                    |error| tracing::warn!(%repo, %error, "slack: a source stays out"),
                )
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
        // One whose settings name no site is mended by a change of them alone, which has the shelf gathered anew.
        let settled =
            |stock: &Result<Stock, Unread>| matches!(stock, Ok(_) | Err(Unread::NoSite));
        let whole = stocks.iter().all(settled) && pages.iter().all(Option::is_some);
        let mut shelf = Shelf {
            pages: pages.into_iter().flatten().flatten().collect(),
            ..Shelf::default()
        };
        for (source, stock) in listed.iter().zip(stocks) {
            let repository = &source.repository;
            let Ok(stock) = stock else {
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
        let site = match &source.at {
            SlackRevision::Main => None,
            SlackRevision::Live { site } => Some(site.as_ref().ok_or(Unread::NoSite)?),
        };
        let main = self.github.repo_default_branch(repo)?;
        let copies = match source.private {
            true => &self.signed,
            false => &self.copies,
        };
        let copy = copies.of(repo);
        copy.fetch(&BTreeSet::from([main.clone()]), &BTreeSet::new())?;
        let tip = copy.base(&main)?;
        let (commit, version) = match site {
            None => (tip, ReadVersion::Main),
            Some(site) => (self.live(&copy, site, &main, &tip)?, ReadVersion::Live),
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

    /// The commit that `site`'s users have: the only one it names that `tip` of `main` in `copy` holds. A release that
    /// went live by another way than the last one is seen too.
    fn live(
        &self,
        copy: &Mirror<'_>,
        site: &HttpsAddress,
        main: &str,
        tip: &Sha,
    ) -> Result<Sha, Unread> {
        let named = self.sites.commits(site)?;
        let on_main = copy.history(tip.as_str())?;
        let held: Vec<Sha> = named
            .into_iter()
            .filter(|commit| on_main.contains(commit))
            .collect();
        match <[Sha; 1]>::try_from(held) {
            Ok([live]) => Ok(live),
            Err(held) => Err(Unread::Unsaid {
                site: site.clone(),
                held: held.len(),
                main: main.to_owned(),
            }),
        }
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
