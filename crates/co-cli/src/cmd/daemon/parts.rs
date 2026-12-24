//! The daemon's parts that a company switches on with a settings file of their own: what each file says, read once as
//! the daemon starts.

use co_core::{Build, ConfigError, MainRow};
use co_reader::ReaderToml;
use co_watch::alertwatch::AlertSource;
use co_watch::checks::Check;
use co_watch::hook::IssueWatch;
use co_watch::pace::Budget;
use co_watch::runwatch::Watched;

/// What the files say; a part whose file does not read has nothing to do.
#[derive(Debug, Default)]
pub struct Parts {
    /// The main branches `runs.toml` has watched.
    pub mains: Vec<MainRow>,
    /// The issues `issues.toml` has somebody told of, and the model that sums one up.
    pub issues: Option<(Vec<IssueWatch>, ReaderToml)>,
    /// Where `alerts.toml` has the site's alerts read.
    pub alerts: Option<AlertSource>,
    /// The workflows whose runs `runs.toml` has watched.
    pub runs: Option<Vec<Watched>>,
    /// The programs `checks.toml` has run.
    pub checks: Option<Vec<Check>>,
    /// Where `budget.toml` has the accounts' use read.
    pub budget: Option<Budget>,
}

impl Parts {
    /// The parts in `build`. The log says why a file does not read.
    pub fn of(build: &Build) -> Parts {
        let issues = || {
            let rows = IssueWatch::all(build)?;
            Ok((rows, ReaderToml::of(build)?))
        };
        Parts {
            mains: MainRow::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: no main branch is watched"))
                .unwrap_or_default(),
            issues: issues()
                .inspect_err(|error: &ConfigError| tracing::error!(%error, "co daemon: no watched issue is told"))
                .ok(),
            alerts: AlertSource::of(build)
                .inspect_err(|error| {
                    tracing::error!(%error, "co daemon: the site alerts and the daily line do not run");
                })
                .ok(),
            runs: Watched::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the run watch does not run"))
                .ok(),
            checks: Check::all(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the company's own checks do not run"))
                .ok(),
            budget: Budget::of(build)
                .inspect_err(|error| tracing::error!(%error, "co daemon: the weekly budget's pace is not told"))
                .ok(),
        }
    }
}
