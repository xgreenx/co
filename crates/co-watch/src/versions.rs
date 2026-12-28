//! `versions.read`: the image versions a repository pins for the two places they run at, and how far apart they are, from
//! the report its own check keeps at each run on `main`. It says what is pinned, not what runs. The report is read at an
//! ask, once the last look is [`PERIOD`] old; a look that fails leaves the last report standing, with the reason. Each text leaves as the owner's page may show it.

use std::{
    collections::BTreeMap,
    slice,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Build,
    Clock,
    PullRequestRef,
    Refusal,
    RunRef,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::{
    GitHub,
    GitHubError,
    WorkflowRun,
};
use co_shown::{
    Line,
    PageScreen,
    Places,
    Screens,
    VersionsReport,
};
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

/// How long a look at the runs stands.
pub const PERIOD: Duration = Duration::from_secs(15 * 60);
/// The largest report read, in bytes.
pub const MOST: u64 = 64 * 1024;
/// What starts a run on `main` that reports main's own pins.
const EVENTS: [&str; 2] = ["push", "schedule"];
/// The report's shape this reads.
const SCHEMA: u32 = 1;

/// `versions.read`: the versions pinned for the two places.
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
        let [first, second] = &report.places;
        let version =
            |of: &Option<Line>| of.as_ref().map_or("none".to_owned(), Line::to_string);
        let image = |image: &Image| {
            let (of_first, of_second) = (version(&image.first), version(&image.second));
            format!("{}: {first} {of_first}, {second} {of_second}\n", image.name)
        };
        let images: String = report.images.iter().map(image).collect();
        Some(format!(
            "The versions on {first} and {second}, as of {}.\n{images}",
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
    /// What the two places are called, the one that a new version reaches first before the other.
    pub places: [Line; 2],
    /// Each image and what the two places pin of it, without one that names what the page never shows.
    pub images: Vec<Image>,
}

/// An image at both places. Its two versions keep the names on the wire that they have for every company.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// The last part of its repository.
    pub name: Line,
    /// How the two places' pins stand to each other.
    pub state: Gap,
    /// The newest version the first place pins; none where no tag is one.
    #[serde(rename = "testnet")]
    pub first: Option<Line>,
    /// The newest version the second place pins; none where no tag is one.
    #[serde(rename = "mainnet")]
    pub second: Option<Line>,
    /// The leave of a gap to stand.
    pub hold: Option<Hold>,
    /// The tag of each release between the two versions.
    pub releases: Vec<Line>,
}

/// How the two places' pins of an image stand to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    /// The same version.
    Same,
    /// The first place pins a newer one.
    #[serde(rename = "testnet_ahead")]
    FirstAhead,
    /// The second place pins none.
    #[serde(rename = "testnet_only")]
    FirstOnly,
    /// The second place pins a newer one.
    #[serde(rename = "mainnet_ahead")]
    SecondAhead,
    /// One version under two digests.
    Digest,
    /// The same newest version, and other ones pinned beside it.
    Older,
    /// A tag that is no version.
    Unparsed,
}

impl Gap {
    /// The gap that the check of a repository with `places` calls `state`: `staging_ahead` where the first is `staging`.
    fn of(state: &str, places: &Places) -> Option<Gap> {
        let Places { first, second } = places;
        Some(match state {
            "same" => Gap::Same,
            "digest" => Gap::Digest,
            "older" => Gap::Older,
            "unparsed" => Gap::Unparsed,
            _ if state.strip_suffix("_ahead") == Some(first) => Gap::FirstAhead,
            _ if state.strip_suffix("_only") == Some(first) => Gap::FirstOnly,
            _ if state.strip_suffix("_ahead") == Some(second) => Gap::SecondAhead,
            _ => return None,
        })
    }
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
    state: String,
    hold: Option<RawHold>,
    releases: Vec<RawRelease>,
    /// What each place pins, by its name, beside fields that are not read.
    #[serde(flatten)]
    rest: BTreeMap<String, RawField>,
}

/// A field that only the names of the places tell from the others.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum RawField {
    Pins(RawPins),
    Other(IgnoredAny),
}

/// An image as the check writes it, its fields told apart by the names of the places.
#[derive(Clone)]
struct Pinned {
    name: String,
    state: Gap,
    first: Option<String>,
    second: Option<String>,
    hold: Option<RawHold>,
    releases: Vec<RawRelease>,
}

/// What a place pins, as the check writes it.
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
    /// The image at `places`; an error names what the report does not say of it.
    fn at(self, places: &Places) -> Result<Pinned, String> {
        let RawImage {
            name,
            state,
            hold,
            releases,
            mut rest,
        } = self;
        let state = Gap::of(&state, places)
            .ok_or_else(|| format!("{name} has the unknown state {state:?}"))?;
        let mut newest = |place: &str| match rest.remove(place) {
            Some(RawField::Pins(pins)) => Ok(pins.newest),
            Some(RawField::Other(_)) | None => {
                Err(format!("{name} says nothing of {place}"))
            }
        };
        let (first, second) = (newest(&places.first)?, newest(&places.second)?);
        Ok(Pinned {
            name,
            state,
            first,
            second,
            hold,
            releases,
        })
    }
}

impl Pinned {
    /// The image as `judge` lets the page show it; none where a field of it names what the page never shows.
    fn shown(&self, judge: &Judge<'_>) -> Option<Image> {
        let hold = self.hold.as_ref();
        let texts = [Some(&self.name), self.first.as_ref(), self.second.as_ref()];
        let held = hold
            .into_iter()
            .flat_map(|hold| [&hold.reason, &hold.owner, &hold.link]);
        let tags = self.releases.iter().map(|release| &release.tag);
        let texts = texts.into_iter().flatten().chain(held).chain(tags);
        if judge.screen.names(
            texts.map(String::as_str),
            slice::from_ref(&judge.source.repository),
        ) {
            return None;
        }
        let newest = |version: &Option<String>| judge.line(version.as_deref()?);
        Some(Image {
            name: judge.line(&self.name)?,
            state: self.state,
            first: newest(&self.first),
            second: newest(&self.second),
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
    images: Vec<Pinned>,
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

    /// The newest run on the default branch that ended, whatever its conclusion: the check reports the gaps it fails on.
    fn newest(
        &self,
        source: &VersionsReport,
    ) -> Result<Option<WorkflowRun>, GitHubError> {
        let main = self.github.repo_default_branch(&source.repository)?;
        let mut newest: Option<WorkflowRun> = None;
        for event in EVENTS {
            let runs = self.github.runs(
                &source.repository,
                &source.workflow,
                event,
                Some(&main),
            )?;
            let ended = runs.into_iter().filter(|run| run.conclusion.is_some());
            newest = newest.into_iter().chain(ended).max_by_key(|run| run.id);
        }
        Ok(newest)
    }

    /// The newest report, `last` where no run ended since; a rerun keeps its run's id and starts anew.
    fn look(
        &self,
        source: &VersionsReport,
        last: Option<&Read>,
    ) -> Result<Option<Read>, GitHubError> {
        let Some(newest) = self.newest(source)? else {
            return Ok(last.cloned());
        };
        let run = RunRef {
            repo: source.repository.clone(),
            id: newest.id,
        };
        if let Some(last) =
            last.filter(|last| last.run == run && last.at == newest.started)
        {
            return Ok(Some(last.clone()));
        }
        let text = self.github.run_file(&run, &source.artifact, MOST)?;
        let shape = |answer: String| GitHubError::Shape {
            what: format!("the report of {run}"),
            answer,
        };
        let report: Report =
            serde_json::from_str(&text).map_err(|error| shape(error.to_string()))?;
        if report.schema != SCHEMA {
            return Err(shape(format!("schema {}", report.schema)));
        }
        let images = report
            .images
            .into_iter()
            .map(|image| image.at(&source.places));
        let images = images
            .collect::<Result<Vec<Pinned>, String>>()
            .map_err(shape)?;
        Ok(Some(Read {
            run,
            at: newest.started,
            images,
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
        self.document()?.ok_or_else(|| {
            Refusal::new("versions.read: page.toml names no report of versions")
        })
    }
}

impl<G: GitHub> Versions<G> {
    /// The last report as the page may show it; none where `page.toml` names no report.
    pub fn document(&self) -> Result<Option<Document>, Refusal> {
        let screen = self.screens.screen()?;
        let source = VersionsReport::of(&self.build)?;
        let Some(source) = source else {
            return Ok(None);
        };
        let mut held = self.kept.lock().whole();
        let last = held.take();
        let kept = held.insert(self.refreshed(last, source));
        let judge = Judge {
            screen: &screen,
            source: &kept.source,
        };
        let Places { first, second } = &kept.source.places;
        let (Some(first), Some(second)) = (judge.line(first), judge.line(second)) else {
            return Err(Refusal::new(
                "versions.read: the page may not show a place that page.toml names",
            ));
        };
        Ok(Some(Document {
            report: kept.report.as_ref().map(|read| Reported {
                run: read.run.clone(),
                at: read.at,
                places: [first, second],
                images: read
                    .images
                    .iter()
                    .filter_map(|image| image.shown(&judge))
                    .collect(),
            }),
            failed: kept.failed.as_ref().map(|why| Failed {
                why: judge.line(why),
            }),
        }))
    }
}
