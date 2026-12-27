//! The daemon's parts that a company switches on with a settings file of their own: what each file says, read once as
//! the daemon starts. Without its file a part stays off.

use co_command::ghapp::AppConfig;
use co_core::{
    Build,
    ConfigError,
};
use co_docker::DockerRules;
use co_github::MainRow;
use co_reader::{
    DayToml,
    ReaderToml,
};
use co_watch::{
    alertwatch::AlertSource,
    checks::Check,
    deploys::DeployRow,
    diskspace::Room,
    hook::IssueWatch,
    pace::Budget,
    runwatch::Watched,
    tried::Starts,
    watched::{
        LiveRows,
        RowsRead,
    },
};

use crate::cmd::settings::Setting;

/// Each file with what the daemon leaves undone without it.
const OPTIONAL: [(Setting, &str); 7] = [
    (Setting::Alerts, "the site's alerts"),
    (Setting::Budget, "the weekly budget's pace"),
    (Setting::Checks, "the company's own checks"),
    (Setting::Deploys, "the deployments"),
    (Setting::Docker, "Docker's machine"),
    (Setting::Issues, "the watched issues"),
    (Setting::Runs, "the watched runs and main branches"),
];

/// What the files say; a part whose file does not read, or is not there, has nothing to do.
#[derive(Debug, Default)]
pub struct Parts {
    /// The workflows and the main branches that `runs.toml` has watched, and whose runs an order stops.
    pub watched: LiveRows,
    /// The issues `issues.toml` has somebody told of, and the model that sums one up.
    pub issues: Option<(Vec<IssueWatch>, ReaderToml)>,
    /// The model that reads what the company said in a day, and how, where `reader.toml` has the days read.
    pub days: Option<(String, DayToml)>,
    /// Where `alerts.toml` has the site's alerts read.
    pub alerts: Option<AlertSource>,
    /// The checks of `checks.toml`.
    pub checks: Vec<Check>,
    /// The free disk that `[room]` of `checks.toml` asks for; the defaults where it does not read.
    pub room: Room,
    /// Where `budget.toml` has the accounts' use read.
    pub budget: Budget,
    /// The workflows whose runs deploy something, by `deploys.toml`.
    pub deploys: Vec<DeployRow>,
    /// What `docker.toml` lets Docker's machine take.
    pub docker: Option<DockerRules>,
    /// The company's App, by `app.toml`.
    pub app: Option<AppConfig>,
    /// The task that reviews what requests the owner's review, by `reviews.toml`.
    pub reviews: Option<String>,
    /// Which of these files read.
    pub starts: Starts,
}

impl Parts {
    /// The parts in `build`. The log says why a file does not read, and in one line which files are not there.
    pub fn of(build: &Build) -> Parts {
        let off = Parts::off(build);
        if !off.is_empty() {
            tracing::info!(
                "co daemon: off, for want of their files in build: {}",
                off.join(", ")
            );
        }
        let issues = || -> Result<_, ConfigError> {
            let rows = IssueWatch::all(build)?;
            if rows.is_empty() {
                return Ok(None);
            }
            Ok(Some((rows, ReaderToml::of(build)?)))
        };
        let mut starts = Starts::default();
        let mains =
            starts.part("no main branch is watched", MainRow::all(build).map(Some));
        let runs =
            starts.part("the run watch does not run", Watched::all(build).map(Some));
        let stops = starts.part("no run is stopped", Watched::stops(build).map(Some));
        Parts {
            watched: LiveRows::from(RowsRead { runs, mains, stops }),
            issues: starts.part("no watched issue is told", issues()),
            days: starts.part("no day is read", ReaderToml::days(build)),
            alerts: starts.part(
                "the site alerts and the daily line do not run",
                AlertSource::of(build),
            ),
            checks: starts.part("the company's own checks do not run", Check::all(build)),
            room: starts.part(
                "the disk is watched by the default room",
                Room::in_build(build),
            ),
            budget: starts
                .part("the weekly budget's pace is not told", Budget::of(build)),
            deploys: starts
                .part("the deployments are not followed", DeployRow::all(build)),
            docker: starts.part(
                "nobody can hold Docker's machine, and nothing stops it",
                DockerRules::of(build),
            ),
            app: None,
            reviews: None,
            starts,
        }
    }

    /// Those of a rehearsal in `build`: what a company watches with nothing but `gh` and its own files. The rest reads a
    /// cluster or Docker, starts a model, or tells the outside.
    pub fn rehearsed(build: &Build) -> Parts {
        let Parts {
            watched,
            budget,
            starts,
            ..
        } = Parts::of(build);
        Parts {
            watched: LiveRows::from(RowsRead {
                runs: Some(watched.now().runs.clone()),
                ..RowsRead::default()
            }),
            budget,
            starts,
            ..Parts::default()
        }
    }

    /// The same, with what a company that has an App says in `build` of it.
    pub fn with_app(mut self, build: &Build) -> Parts {
        if AppConfig::named(build) {
            let app = AppConfig::load(build).map(Some);
            self.app = self.starts.part(
                "no review request is told, and no failed delivery is asked for again",
                app,
            );
            self.reviews = self
                .starts
                .part("no review request is told", build.review_task());
        }
        self
    }

    /// What stays off as `build` lacks its file, each with the file's name.
    fn off(build: &Build) -> Vec<String> {
        OPTIONAL
            .iter()
            .filter(|(setting, _)| {
                matches!(build.path().join(setting.file()).try_exists(), Ok(false))
            })
            .map(|(setting, part)| format!("{part} ({setting})"))
            .collect()
    }
}
