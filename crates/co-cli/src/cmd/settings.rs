//! `settings`: the files of the company's `build/` that its services read once, at their start, each read as they read
//! it.

use std::error::Error;
use std::fmt;
use std::process::ExitCode;

use clap::Args;
use co_command::ghapp::AppConfig;
use co_core::{Build, Config, Refusal, System};
use co_messages::queue::QueueCheck;
use co_reader::ReaderToml;
use co_watch::alertwatch::AlertSource;
use co_watch::checks::Check;
use co_watch::pace::Budget;
use co_watch::runwatch::Watched;
use co_watch::weekly::WeeklyRuns;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// `co settings`: the settings the services read at their start, one name a line, as `co update` asks for them.
#[derive(Debug, Args)]
pub struct SettingsArgs {}

impl Command for SettingsArgs {
    /// It reads only the settings, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Reads each file from the main checkout, then prints its name; the first that does not read is the refusal.
    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let main = ctx
            .company
            .build()
            .main_checkout(&System::default())
            .map_err(|e| Refusal::new(format!("co settings: no main checkout: {e}")))?;
        let build = Build::at(main.join("build"));
        for setting in Setting::ALL {
            setting
                .read(&build)
                .map_err(|e| Refusal::new(format!("co settings: build/{setting}: {e}")))?;
            ctx.out.print(format_args!("{setting}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// A file of `build/` that `co daemon` or `co msg ring` reads at its start and never again. A file
/// either of them reads there and this list lacks waits for a restart by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// The clusters and alerts of the site alerts.
    Alerts,
    /// The GitHub App.
    App,
    /// Who approves and merges, and what a secret looks like.
    Approvals,
    /// Where the weekly budget's use is read.
    Budget,
    /// The company's own checks.
    Checks,
    /// The issues somebody is told of.
    Issues,
    /// What the members never take.
    Limits,
    /// The model that reads a report.
    Reader,
    /// The task that takes the review requests.
    Reviews,
    /// The roles, for their weekly runs.
    Roles,
    /// The task routes, read with the approvals.
    Routing,
    /// The workflows whose runs are watched.
    Runs,
}

impl Setting {
    /// Every one of them.
    pub const ALL: [Setting; 12] = [
        Setting::Alerts,
        Setting::App,
        Setting::Approvals,
        Setting::Budget,
        Setting::Checks,
        Setting::Issues,
        Setting::Limits,
        Setting::Reader,
        Setting::Reviews,
        Setting::Roles,
        Setting::Routing,
        Setting::Runs,
    ];

    /// Its file in `build/`.
    pub fn file(self) -> &'static str {
        match self {
            Setting::Alerts => "alerts.toml",
            Setting::App => "app.toml",
            Setting::Approvals => "approvals.toml",
            Setting::Budget => "budget.toml",
            Setting::Checks => "checks.toml",
            Setting::Issues => "issues.toml",
            Setting::Limits => "limits.toml",
            Setting::Reader => "reader.toml",
            Setting::Reviews => "reviews.toml",
            Setting::Roles => "roles.toml",
            Setting::Routing => "routing.toml",
            Setting::Runs => "runs.toml",
        }
    }

    /// Whether the services start only with the file there; without another one, its duty alone does not run.
    fn needed(self) -> bool {
        matches!(self, Setting::Approvals | Setting::Limits | Setting::Routing)
    }

    /// Reads the file in `build` as the services do. One that is not there is refused only where they need it.
    pub fn read(self, build: &Build) -> Result<(), Box<dyn Error>> {
        let path = build.path().join(self.file());
        if !self.needed() && !path.try_exists()? {
            return Ok(());
        }
        match self {
            Setting::Alerts => drop(AlertSource::load(&path)?),
            Setting::App => drop(AppConfig::load(build)?),
            Setting::Approvals | Setting::Routing => drop(Config::load(build)?),
            Setting::Budget => drop(Budget::load(&path)?),
            Setting::Checks => drop(Check::load(&path)?),
            Setting::Issues => drop(build.issue_watch()?),
            Setting::Limits => drop(build.limits()?),
            Setting::Reader => drop(ReaderToml::of(build)?),
            Setting::Reviews => drop(build.review_task()?),
            Setting::Roles => drop(WeeklyRuns::schedules(build)?),
            Setting::Runs => drop(Watched::load(&path)?),
        }
        Ok(())
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.file())
    }
}
