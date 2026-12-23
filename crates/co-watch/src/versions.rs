//! `versions.read`: the image versions a repository pins for testnet and mainnet, and how far apart they are, from the
//! report its own check keeps at each run on `main`. It says what is pinned, not what runs. The report is read at an
//! ask, once the last look is [`PERIOD`] old; a look that fails leaves the last report standing, with the reason.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use co_core::daemon::{Route, Serves};
use co_core::{At, Clock, Refusal, Repo, RunRef};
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

/// The last report, and why the last look failed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// The newest report read; none before the first.
    pub report: Option<Reported>,
    /// Why the last look brought none.
    pub failed: Option<String>,
}

/// A run's report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// The run's page.
    pub run: String,
    /// When the run started.
    pub at: At,
    /// Each image and what the two networks pin of it.
    pub images: Vec<Image>,
}

/// An image on both networks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// The last part of its repository.
    pub name: String,
    /// How the two networks' pins stand to each other.
    pub state: Gap,
    /// What testnet pins.
    pub testnet: Pinned,
    /// What mainnet pins.
    pub mainnet: Pinned,
    /// The gap's leave to stand until a day.
    pub hold: Option<Hold>,
    /// The releases between the two versions.
    pub releases: Vec<Release>,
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

/// What a network pins of an image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    /// Its newest version; none where no tag is one.
    pub newest: Option<String>,
}

/// Leave for a gap to stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Why.
    pub reason: String,
    /// Who gave it.
    pub owner: String,
    /// Its last day.
    pub expires: Date,
    /// Where it was given.
    pub link: String,
}

/// A release of an image's source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Its tag.
    pub tag: String,
    /// Its page.
    pub url: String,
}

/// The file the check keeps.
#[derive(Deserialize)]
struct Report {
    schema: u32,
    images: Vec<Image>,
}

/// Where the report is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The repository.
    pub repo: Repo,
    /// The check's workflow file.
    pub workflow: String,
    /// The artifact that holds the report.
    pub artifact: String,
}

impl Source {
    /// The newest run on `main` that ended, whatever its conclusion: the check reports the gaps it fails on.
    fn newest(&self, github: &impl GitHub) -> Result<Option<WorkflowRun>, GitHubError> {
        let mut newest: Option<WorkflowRun> = None;
        for event in EVENTS {
            let runs = github.runs(&self.repo, &self.workflow, event, Some("main"))?;
            let ended = runs.into_iter().filter(|run| run.conclusion.is_some());
            newest = newest.into_iter().chain(ended).max_by_key(|run| run.id);
        }
        Ok(newest)
    }

    /// The report `run` kept.
    fn report(&self, github: &impl GitHub, run: WorkflowRun) -> Result<Reported, GitHubError> {
        let of = RunRef {
            repo: self.repo.clone(),
            id: run.id,
        };
        let text = github.run_file(&of, &self.artifact, MOST)?;
        let shape = |answer: String| GitHubError::Shape {
            what: format!("the report of {}", run.url),
            answer,
        };
        let report: Report = serde_json::from_str(&text).map_err(|error| shape(error.to_string()))?;
        if report.schema != SCHEMA {
            return Err(shape(format!("schema {}", report.schema)));
        }
        Ok(Reported {
            run: run.url,
            at: run.started,
            images: report.images,
        })
    }
}

/// The last look at the runs.
#[derive(Default)]
struct Kept {
    looked: Option<Timestamp>,
    document: Document,
}

/// The `versions.read` route's handler, and the last report it read.
pub struct Versions<G> {
    source: Source,
    github: Arc<G>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// Held over a look, so two asks at once look once.
    kept: Mutex<Kept>,
}

impl<G: GitHub> Versions<G> {
    /// The reports at `source`, as `github` gives them.
    pub fn of(source: Source, github: Arc<G>, clock: Arc<dyn Clock + Send + Sync>) -> Versions<G> {
        Versions {
            source,
            github,
            clock,
            kept: Mutex::default(),
        }
    }

    /// The newest report, `last` where no run ended since; a rerun keeps its run's page and starts anew.
    fn look(&self, last: Option<&Reported>) -> Result<Option<Reported>, GitHubError> {
        match self.source.newest(&*self.github)? {
            Some(run) if last.is_none_or(|last| (&last.run, last.at) != (&run.url, run.started)) => {
                self.source.report(&*self.github, run).map(Some)
            }
            _ => Ok(last.cloned()),
        }
    }
}

impl<G: GitHub + Send + Sync> Serves for Versions<G> {
    type Route = VersionsRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<Document, Refusal> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.clock.now();
        if kept
            .looked
            .is_none_or(|looked| now.duration_since(looked).unsigned_abs() >= PERIOD)
        {
            kept.looked = Some(now);
            match self.look(kept.document.report.as_ref()) {
                Ok(report) => kept.document = Document { report, failed: None },
                Err(error) => {
                    tracing::warn!(%error, "co_watch::versions::Versions::serve: no report of the pinned versions");
                    kept.document.failed = Some(error.to_string());
                }
            }
        }
        Ok(kept.document.clone())
    }
}
