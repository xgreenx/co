//! The daemon's parts that a company switches on with a settings file of their own: what each file says, read once as
//! the daemon starts. Without its file a part stays off.

use co_core::{Build, ConfigError, MainRow};
use co_reader::ReaderToml;
use co_watch::alertwatch::AlertSource;
use co_watch::checks::Check;
use co_watch::hook::IssueWatch;
use co_watch::pace::Budget;
use co_watch::runwatch::Watched;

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
    /// The main branches `runs.toml` has watched.
    pub mains: Vec<MainRow>,
    /// The issues `issues.toml` has somebody told of, and the model that sums one up.
    pub issues: Option<(Vec<IssueWatch>, ReaderToml)>,
    /// Where `alerts.toml` has the site's alerts read.
    pub alerts: Option<AlertSource>,
    /// The workflows whose runs `runs.toml` has watched.
    pub runs: Vec<Watched>,
    /// The programs `checks.toml` has run.
    pub checks: Vec<Check>,
    /// Where `budget.toml` has the accounts' use read.
    pub budget: Budget,
}

impl Parts {
    /// The parts in `build`. The log says why a file does not read, and in one line which files are not there.
    pub fn of(build: &Build) -> Parts {
        let off = Parts::off(build);
        if !off.is_empty() {
            tracing::info!("co daemon: off, for want of their files in build: {}", off.join(", "));
        }
        let issues = || {
            let rows = IssueWatch::all(build)?;
            if rows.is_empty() {
                return Ok(None);
            }
            Ok(Some((rows, ReaderToml::of(build)?)))
        };
        Parts {
            mains: MainRow::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: no main branch is watched"))
                .unwrap_or_default(),
            issues: issues()
                .inspect_err(|error: &ConfigError| tracing::error!(%error, "co daemon: no watched issue is told"))
                .ok()
                .flatten(),
            alerts: AlertSource::of(build)
                .inspect_err(|error| {
                    tracing::error!(%error, "co daemon: the site alerts and the daily line do not run");
                })
                .ok()
                .flatten(),
            runs: Watched::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the run watch does not run"))
                .unwrap_or_default(),
            checks: Check::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the company's own checks do not run"))
                .unwrap_or_default(),
            budget: Budget::of(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the weekly budget's pace is not told"))
                .unwrap_or_default(),
        }
    }

    /// What stays off as `build` lacks its file, each with the file's name.
    fn off(build: &Build) -> Vec<String> {
        OPTIONAL
            .iter()
            .filter(|(setting, _)| matches!(build.path().join(setting.file()).try_exists(), Ok(false)))
            .map(|(setting, part)| format!("{part} ({setting})"))
            .collect()
    }
}
