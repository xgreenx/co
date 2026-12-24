//! `versions.read`: the image versions a repository pins for testnet and mainnet, and how far apart they are, from the
//! report its own check keeps at each run on `main`. It says what is pinned, not what runs. The report is read at an
//! ask, once the last look is [`PERIOD`] old; a look that fails leaves the last report standing, with the reason. Each text leaves as the owner's page may show it.

use std::slice;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use co_core::daemon::{Route, Serves};
use co_core::{At, Build, Clock, Line, PageScreen, PullRequestRef, Refusal, RunRef, Screens, VersionsReport};
use co_github::{GitHub, GitHubError, WorkflowRun};
use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// How long a look at the runs stands.
pub const PERIOD: Duration = Duration::from_secs(15 * 60);
/// The largest report read, in bytes.
pub const MOST: u64 = 64 * 1024;
/// What starts a run on `main` that reports main's own pins.
const EVENTS: [&str; 2] = ["push", "schedule"];
/// The report's shape this reads.
const SCHEMA: u32 = 1;

/// `versions.read`: the versions pinned for testnet and mainnet.
pub struct VersionsRoute;

impl Route for VersionsRoute {
    const NAME: &'static str = "versions.read";
    type Ask = ();
    type Answer = Document;
    const WRITES: bool = false;
}

/// The last report as the page may show it, and how the last look failed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// The newest report read; none before the first.
    pub report: Option<Reported>,
    /// Set where the last look brought none.
    pub failed: Option<Failed>,
}

impl Document {
    /// The report in words, a line for each image; none before the first.
    pub fn told(&self) -> Option<String> {
        let report = self.report.as_ref()?;
        let version = |of: &Option<Line>| of.as_ref().map_or("none".to_owned(), Line::to_string);
        let image = |image: &Image| {
            let (testnet, mainnet) = (version(&image.testnet), version(&image.mainnet));
            format!("{}: testnet {testnet}, mainnet {mainnet}\n", image.name)
        };
        let images: String = report.images.iter().map(image).collect();
        Some(format!(
            "The versions on testnet and mainnet, as of {}.\n{images}",
            report.at
        ))
    }
}

/// A look at the runs that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    /// Why; none where the page may not show it.
    pub why: Option<Line>,
}

/// A run's report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// The run.
    pub run: RunRef,
    /// When its latest attempt started.
    pub at: At,
    /// Each image and what the two networks pin of it, without one that names what the page never shows.
    pub images: Vec<Image>,
}

/// An image on both networks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// The last part of its repository.
    pub name: Line,
    /// How the two networks' pins stand to each other.
    pub state: Gap,
    /// The newest version testnet pins; none where no tag is one.
    pub testnet: Option<Line>,
    /// The newest version mainnet pins; none where no tag is one.
    pub mainnet: Option<Line>,
    /// The leave of a gap to stand.
    pub hold: Option<Hold>,
    /// The tag of each release between the two versions.
    pub releases: Vec<Line>,
}

/// How testnet's and mainnet's pins of an image stand to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// The same version.
    Same,
    /// Testnet pins a newer one.
    TestnetAhead,
    /// Mainnet pins none.
    TestnetOnly,
    /// Mainnet pins a newer one.
    MainnetAhead,
    /// One version under two digests.
    Digest,
    /// The same newest version, and other ones pinned beside it.
    Older,
    /// A tag that is no version.
    Unparsed,
}

/// Leave for a gap to stand until a day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Why.
    pub reason: Option<Line>,
    /// Who gave it.
    pub owner: Option<Line>,
    /// Its last day.
    pub expires: Date,
    /// The pull request that gave it; none where it links something else.
    pub pr: Option<PullRequestRef>,
}

/// The file the check keeps, as far as it is read.
#[derive(Clone, Deserialize)]
struct Report {
    schema: u32,
    images: Vec<RawImage>,
}

/// An image as the check writes it.
#[derive(Clone, Deserialize)]
struct RawImage {
    name: String,
    state: Gap,
    testnet: RawPins,
    mainnet: RawPins,
    hold: Option<RawHold>,
    releases: Vec<RawRelease>,
}

/// What a network pins, as the check writes it.
#[derive(Clone, Deserialize)]
struct RawPins {
    newest: Option<String>,
}

/// A gap's leave, as the check writes it.
#[derive(Clone, Deserialize)]
struct RawHold {
    reason: String,
    owner: String,
    expires: Date,
    link: String,
}

/// A release, as the check writes it.
#[derive(Clone, Deserialize)]
struct RawRelease {
    tag: String,
}

impl RawImage {
    /// The image as `judge` lets the page show it; none where a field of it names what the page never shows.
    fn shown(&self, judge: &Judge<'_>) -> Option<Image> {
        let hold = self.hold.as_ref();
        let texts = [
            Some(&self.name),
            self.testnet.newest.as_ref(),
            self.mainnet.newest.as_ref(),
        ];
        let held = hold
            .into_iter()
            .flat_map(|hold| [&hold.reason, &hold.owner, &hold.link]);
        let tags = self.releases.iter().map(|release| &release.tag);
        let texts = texts.into_iter().flatten().chain(held).chain(tags);
        if judge
            .screen
            .names(texts.map(String::as_str), slice::from_ref(&judge.source.repository))
        {
            return None;
        }
        let newest = |pins: &RawPins| judge.line(pins.newest.as_deref()?);
        Some(Image {
            name: judge.line(&self.name)?,
            state: self.state,
            testnet: newest(&self.testnet),
            mainnet: newest(&self.mainnet),
            hold: hold.map(|hold| Hold {
                reason: judge.line(&hold.reason),
                owner: judge.line(&hold.owner),
                expires: hold.expires,
                pr: hold.link.parse().ok(),
            }),
            releases: self
                .releases
                .iter()
                .filter_map(|release| judge.line(&release.tag))
                .collect(),
        })
    }
}

/// What the page may show of the texts of `source`.
struct Judge<'j> {
    screen: &'j PageScreen,
    source: &'j VersionsReport,
}

impl Judge<'_> {
    /// `text` as the page may show it.
    fn line(&self, text: &str) -> Option<Line> {
        Line::of(text, self.screen, slice::from_ref(&self.source.repository)).ok()
    }
}

/// A report, and the run that kept it.
#[derive(Clone)]
struct Read {
    run: RunRef,
    at: At,
    images: Vec<RawImage>,
}

/// The last look at one source's runs.
struct Kept {
    source: VersionsReport,
    looked: Timestamp,
    report: Option<Read>,
    failed: Option<String>,
}

/// The `versions.read` route's handler, and the last report it read.
pub struct Versions<G> {
    build: Build,
    github: Arc<G>,
    screens: Arc<dyn Screens>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// Held over a look, so two asks at once look once.
    kept: Mutex<Option<Kept>>,
}

impl<G: GitHub> Versions<G> {
    /// The reports `page.toml` of `build` names, as `github` gives them and `screens` judges them.
    pub fn of(
        build: Build,
        github: Arc<G>,
        screens: Arc<dyn Screens>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Versions<G> {
        Versions {
            build,
            github,
            screens,
            clock,
            kept: Mutex::default(),
        }
    }

    /// The newest run on `main` that ended, whatever its conclusion: the check reports the gaps it fails on.
    fn newest(&self, source: &VersionsReport) -> Result<Option<WorkflowRun>, GitHubError> {
        let mut newest: Option<WorkflowRun> = None;
        for event in EVENTS {
            let runs = self
                .github
                .runs(&source.repository, &source.workflow, event, Some("main"))?;
            let ended = runs.into_iter().filter(|run| run.conclusion.is_some());
            newest = newest.into_iter().chain(ended).max_by_key(|run| run.id);
        }
        Ok(newest)
    }

    /// The newest report, `last` where no run ended since; a rerun keeps its run's id and starts anew.
    fn look(&self, source: &VersionsReport, last: Option<&Read>) -> Result<Option<Read>, GitHubError> {
        let Some(newest) = self.newest(source)? else {
            return Ok(last.cloned());
        };
        let run = RunRef {
            repo: source.repository.clone(),
            id: newest.id,
        };
        if let Some(last) = last.filter(|last| last.run == run && last.at == newest.started) {
            return Ok(Some(last.clone()));
        }
        let text = self.github.run_file(&run, &source.artifact, MOST)?;
        let shape = |answer: String| GitHubError::Shape {
            what: format!("the report of {run}"),
            answer,
        };
        let report: Report = serde_json::from_str(&text).map_err(|error| shape(error.to_string()))?;
        if report.schema != SCHEMA {
            return Err(shape(format!("schema {}", report.schema)));
        }
        Ok(Some(Read {
            run,
            at: newest.started,
            images: report.images,
        }))
    }

    /// What is kept of `source` once the last look is [`PERIOD`] old or was at another source.
    fn refreshed(&self, last: Option<Kept>, source: VersionsReport) -> Kept {
        let now = self.clock.now();
        let last = last.filter(|kept| kept.source == source);
        let fresh = |kept: &Kept| now.duration_since(kept.looked).unsigned_abs() < PERIOD;
        let report = match last {
            Some(kept) if fresh(&kept) => return kept,
            last => last.and_then(|kept| kept.report),
        };
        let (report, failed) = match self.look(&source, report.as_ref()) {
            Ok(report) => (report, None),
            Err(error) => {
                tracing::warn!(%error, "co_watch::versions::Versions::refreshed: no report of the pinned versions");
                (report, Some(error.to_string()))
            }
        };
        Kept {
            source,
            looked: now,
            report,
            failed,
        }
    }
}

impl<G: GitHub + Send + Sync> Serves for Versions<G> {
    type Route = VersionsRoute;
    type Error = Refusal;

    /// Refused where the page's settings do not read, or name no report.
    fn serve(&self, (): ()) -> Result<Document, Refusal> {
        self.document()?
            .ok_or_else(|| Refusal::new("versions.read: page.toml names no report of versions"))
    }
}

impl<G: GitHub> Versions<G> {
    /// The last report as the page may show it; none where `page.toml` names no report.
    pub fn document(&self) -> Result<Option<Document>, Refusal> {
        let screen = self.screens.screen()?;
        let source = self
            .build
            .versions_report()
            .map_err(|error| Refusal::new(error.to_string()))?;
        let Some(source) = source else {
            return Ok(None);
        };
        let mut held = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let last = held.take();
        let kept = held.insert(self.refreshed(last, source));
        let judge = Judge {
            screen: &screen,
            source: &kept.source,
        };
        Ok(Some(Document {
            report: kept.report.as_ref().map(|read| Reported {
                run: read.run.clone(),
                at: read.at,
                images: read.images.iter().filter_map(|image| image.shown(&judge)).collect(),
            }),
            failed: kept.failed.as_ref().map(|why| Failed { why: judge.line(why) }),
        }))
    }
}
