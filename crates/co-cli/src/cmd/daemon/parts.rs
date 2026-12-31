//! The daemon's parts that a company switches on with a settings file of their own: what each file says, read as the
//! daemon starts and again whenever the settings changed. Without its file a part stays off.

use std::{
    collections::BTreeMap,
    path::PathBuf,
};

use co_command::ghapp::AppConfig;
use co_core::{
    Build,
    ConfigError,
    Live,
    Refusal,
    RoleNames,
    System,
};
use co_docker::DockerRules;
use co_github::{
    Hooks,
    MainRow,
    SecondLook,
};
use co_ledger::times::Waits;
use co_reader::{
    DayToml,
    ReaderToml,
};
use co_run::Runners;
use co_shown::{
    PageFile,
    Site,
};
use co_usage::Prices;
use co_watch::{
    alertwatch::AlertSource,
    checks::Check,
    deploys::DeployRow,
    diskspace::Room,
    hook::{
        IssueWatch,
        WatchedIssues,
    },
    pace::Budget,
    runwatch::Watched,
    tried::Starts,
    watched::WatchedRows,
    watches::Watch,
    weekly::{
        Every,
        WeeklyRuns,
    },
};

use crate::cmd::{
    settings::Setting,
    update::version::Trials,
};

/// Each file with what the daemon leaves undone without it.
const OPTIONAL: [(Setting, &str); 8] = [
    (Setting::Alerts, "the site's alerts"),
    (Setting::Budget, "the weekly budget's pace"),
    (Setting::Checks, "the company's own checks"),
    (Setting::Deploys, "the deployments"),
    (Setting::Docker, "Docker's machine"),
    (Setting::Issues, "the watched issues"),
    (Setting::Runs, "the watched runs and main branches"),
    (Setting::Watches, "the company's own watches"),
];

/// What the log says where `times.toml` does not read.
const WAITS_UNREAD: &str = "the calls for reviews wait as long as without the file";

/// What the files say at one read; a part whose file does not read, or is not there, has nothing to do.
#[derive(Debug, Default)]
pub struct PartsRead {
    /// The workflows and the main branches that `runs.toml` has watched, and whose runs an order stops.
    pub watched: WatchedRows,
    /// The issues `issues.toml` has somebody told of.
    pub issues: Option<WatchedIssues>,
    /// The model that reads what the company said in a day, and how, where `reader.toml` has the days read.
    pub days: Option<(String, DayToml)>,
    /// Where `alerts.toml` has the site's alerts read.
    pub alerts: Option<AlertSource>,
    /// The checks of `checks.toml`.
    pub checks: Vec<Check>,
    /// The watches of `watches.toml`.
    pub watches: Vec<Watch>,
    /// The free disk that `[room]` of `checks.toml` asks for; the defaults where it does not read.
    pub room: Room,
    /// Where `budget.toml` has the accounts' use read.
    pub budget: Budget,
    /// The workflows whose runs deploy something, by `deploys.toml`; none where it does not read, so that nobody takes a
    /// run for one that deploys nothing.
    pub deploys: Option<Vec<DeployRow>>,
    /// What `docker.toml` lets Docker's machine take.
    pub docker: Option<DockerRules>,
    /// The company's App, by `app.toml`.
    pub app: Option<AppConfig>,
    /// The task that reviews what requests the owner's review, by `reviews.toml`.
    pub reviews: Option<String>,
    /// When each role's weekly run is due, by `roles.toml`.
    pub weekly: BTreeMap<String, Every>,
    /// Who reads a request again after a push, by `second-look.toml`.
    pub second_look: SecondLook,
    /// How long the calls for reviews wait, by `times.toml`.
    pub waits: Waits,
    /// What a model's tokens cost, by `prices.toml`; the shipped prices where it does not read.
    pub prices: Prices,
    /// Which of these files read.
    pub starts: Starts,
}

impl PartsRead {
    /// The parts in `build`. The log says why a file does not read.
    pub fn of(build: &Build) -> PartsRead {
        let issues = || -> Result<_, ConfigError> {
            let rows = IssueWatch::all(build)?;
            if rows.is_empty() {
                return Ok(None);
            }
            let ReaderToml { model, .. } = ReaderToml::of(build)?;
            Ok(Some(WatchedIssues { rows, model }))
        };
        let mut starts = Starts::default();
        PartsRead {
            watched: WatchedRows {
                mains: starts.part(
                    "mains",
                    "no main branch is watched",
                    MainRow::all(build),
                ),
                runs: starts.part(
                    "runs",
                    "the run watch does not run",
                    Watched::all(build),
                ),
                stops: starts.part("stops", "no run is stopped", Watched::stops(build)),
                runners: starts.part(
                    "runners",
                    "a failed run names its tests as co ships it",
                    Runners::of(build),
                ),
            },
            issues: starts.part("issues", "no watched issue is told", issues()),
            days: starts.part("days", "no day is read", ReaderToml::days(build)),
            alerts: starts.part(
                "alerts",
                "the site alerts and the daily line do not run",
                AlertSource::of(build),
            ),
            checks: starts.part(
                "checks",
                "the company's own checks do not run",
                Check::all(build),
            ),
            watches: starts.part(
                "watches",
                "the company's own watches do not run, and nobody hears an alarm of theirs",
                Watch::all(build),
            ),
            room: starts.part(
                "room",
                "the disk is watched by the default room",
                Room::in_build(build),
            ),
            budget: starts.part(
                "budget",
                "the weekly budget's pace is not told",
                Budget::of(build),
            ),
            deploys: starts.part(
                "deploys",
                "the deployments are not followed, and no order on a run is taken",
                DeployRow::all(build).map(Some),
            ),
            docker: starts.part(
                "docker",
                "nobody can hold Docker's machine, and nothing stops it",
                DockerRules::of(build),
            ),
            weekly: starts.part(
                "weekly",
                "the weekly runs are not told",
                WeeklyRuns::schedules(build),
            ),
            second_look: starts.part(
                "second_look",
                "every reviewer reads a request again after a push",
                SecondLook::of(build),
            ),
            waits: starts.part("waits", WAITS_UNREAD, Waits::of(build)),
            prices: PartsRead::prices(build, &mut starts),
            app: None,
            reviews: None,
            starts,
        }
    }

    /// What a model's tokens cost, by `build`.
    fn prices(build: &Build, starts: &mut Starts) -> Prices {
        starts.part(
            "prices",
            "the tokens are counted at the shipped prices",
            Prices::of(build),
        )
    }

    /// Those of a rehearsal in `build`: what a company watches with nothing but `gh` and its own files. The rest reads a
    /// cluster or Docker, starts a model, or tells the outside.
    pub fn rehearsed(build: &Build) -> PartsRead {
        let PartsRead {
            watched,
            budget,
            weekly,
            second_look,
            waits,
            prices,
            starts,
            ..
        } = PartsRead::of(build);
        PartsRead {
            watched: WatchedRows {
                runs: watched.runs,
                runners: watched.runners,
                ..WatchedRows::default()
            },
            budget,
            weekly,
            second_look,
            waits,
            prices,
            starts,
            ..PartsRead::default()
        }
    }

    /// Those over a copy of a store: it watches nothing.
    fn copied(build: &Build) -> PartsRead {
        let mut starts = Starts::default();
        PartsRead {
            second_look: starts.part(
                "second_look",
                "every reviewer reads a request again after a push",
                SecondLook::of(build),
            ),
            waits: starts.part("waits", WAITS_UNREAD, Waits::of(build)),
            prices: PartsRead::prices(build, &mut starts),
            starts,
            ..PartsRead::default()
        }
    }

    /// The same, with what a company that has an App says in `build` of it.
    pub fn with_app(mut self, build: &Build) -> PartsRead {
        if AppConfig::named(build) {
            let app = AppConfig::load(build).map(Some);
            self.app = self.starts.part(
                "app",
                "no review request is told, and no failed delivery is asked for again",
                app,
            );
            self.reviews = self.starts.part(
                "reviews",
                "no review request is told",
                build.review_task(),
            );
        }
        self
    }
}

/// Whose parts they are, and the build folders that hold their files.
#[derive(Clone, Debug)]
pub enum PartsOf {
    /// The company's own daemon.
    Company {
        /// That of the main checkout.
        main: Build,
        /// That of the program, which names the App.
        own: Build,
    },
    /// A rehearsal's.
    Rehearsal(Build),
    /// A daemon's over a copy of a store.
    Copy(Build),
}

impl PartsOf {
    /// What the files say now.
    fn read(&self) -> PartsRead {
        match self {
            PartsOf::Company { main, own } => PartsRead::of(main).with_app(own),
            PartsOf::Rehearsal(build) => PartsRead::rehearsed(build),
            PartsOf::Copy(build) => PartsRead::copied(build),
        }
    }

    /// The build of the settings that the whole process goes by.
    fn own(&self) -> &Build {
        match self {
            PartsOf::Company { own, .. } => own,
            PartsOf::Rehearsal(build) | PartsOf::Copy(build) => build,
        }
    }
}

/// What the daemon's process is built on, so that another one needs a start.
#[derive(Debug, PartialEq, Eq)]
struct Fixed {
    /// Whether the main checkout follows main, by `version.toml`.
    follows: bool,
    /// What the roles are called, by `roles.toml`.
    names: RoleNames,
    /// The file that keeps the builds quiet, by `page.toml`.
    quiet: Option<PathBuf>,
    /// The owner's page and its sign-in, by `page.toml` on origin's main.
    site: Option<Site>,
}

impl Fixed {
    /// That in `build`.
    fn of(build: &Build) -> Result<Fixed, Refusal> {
        let paged = PageFile::path(build).exists();
        let site = paged.then(|| Site::on_main(build, &System::default()));
        Ok(Fixed {
            follows: Trials::of(build).map_err(Refusal::of)?.follow,
            names: build.role_names().map_err(Refusal::of)?,
            quiet: PageFile::quiet(build).map_err(Refusal::of)?,
            site: site.transpose()?.flatten(),
        })
    }
}

/// What the parts go by now. [`Parts::take`] renews it, and each part hears of its own.
#[derive(Debug)]
pub struct Parts {
    /// [`PartsRead::watched`].
    pub watched: Live<WatchedRows>,
    /// [`PartsRead::issues`].
    pub issues: Live<Option<WatchedIssues>>,
    /// [`PartsRead::days`].
    pub days: Live<Option<(String, DayToml)>>,
    /// [`PartsRead::alerts`].
    pub alerts: Live<Option<AlertSource>>,
    /// [`PartsRead::checks`].
    pub checks: Live<Vec<Check>>,
    /// [`PartsRead::watches`].
    pub watches: Live<Vec<Watch>>,
    /// [`PartsRead::room`].
    pub room: Live<Room>,
    /// [`PartsRead::budget`].
    pub budget: Live<Budget>,
    /// [`PartsRead::deploys`].
    pub deploys: Live<Option<Vec<DeployRow>>>,
    /// [`PartsRead::docker`]; none where nobody keeps the machine.
    pub docker: Option<Live<DockerRules>>,
    /// [`PartsRead::app`].
    pub app: Option<AppConfig>,
    /// [`PartsRead::reviews`].
    pub reviews: Live<Option<String>>,
    /// [`PartsRead::weekly`].
    pub weekly: Live<BTreeMap<String, Every>>,
    /// [`PartsRead::second_look`].
    pub second_look: Live<SecondLook>,
    /// [`PartsRead::waits`].
    pub waits: Live<Waits>,
    /// [`PartsRead::prices`].
    pub prices: Live<Prices>,
    /// [`PartsRead::starts`].
    pub starts: Live<Starts>,
    of: PartsOf,
    /// None where it did not read.
    fixed: Option<Fixed>,
}

/// Files that stand now and are ready to be taken: each one read.
pub struct Ready {
    read: PartsRead,
    fixed: Fixed,
}

impl Parts {
    /// The webhook of the App on the accounts it is installed on; every other repository is known by its own events.
    pub(crate) fn hooks(&self) -> Hooks {
        Hooks::of(self.app.iter().flat_map(|app| app.installations.keys()))
    }

    /// The parts as their files stand. The log says in one line which files are not there.
    pub fn of(of: PartsOf) -> Parts {
        if let PartsOf::Company { main, .. } | PartsOf::Rehearsal(main) = &of {
            let off = Parts::off(main);
            if !off.is_empty() {
                tracing::info!(
                    "co daemon: off, for want of their files in build: {}",
                    off.join(", ")
                );
            }
        }
        let fixed = Fixed::of(of.own()).inspect_err(|error| {
            tracing::error!(%error, "co daemon: a change of the settings needs a start")
        });
        let PartsRead {
            watched,
            issues,
            days,
            alerts,
            checks,
            watches,
            room,
            budget,
            deploys,
            docker,
            app,
            reviews,
            weekly,
            second_look,
            waits,
            prices,
            starts,
        } = of.read();
        Parts {
            watched: watched.into(),
            issues: issues.into(),
            days: days.into(),
            alerts: alerts.into(),
            checks: checks.into(),
            watches: watches.into(),
            room: room.into(),
            budget: budget.into(),
            deploys: deploys.into(),
            docker: docker.map(Live::from),
            app,
            reviews: reviews.into(),
            weekly: weekly.into(),
            second_look: second_look.into(),
            waits: waits.into(),
            prices: prices.into(),
            starts: starts.into(),
            fixed: fixed.ok(),
            of,
        }
    }

    /// The files that stand now; refused where one of them does not read.
    pub fn ready(&self) -> Result<Ready, Refusal> {
        let read = self.of.read();
        if let Some(why) = read.starts.failed() {
            return Err(Refusal::new(why));
        }
        let fixed = Fixed::of(self.of.own())?;
        Ok(Ready { read, fixed })
    }

    /// Whether only a start brings what `ready` says.
    pub fn needs_start(&self, ready: &Ready) -> bool {
        self.fixed.as_ref() != Some(&ready.fixed)
            || self.app != ready.read.app
            || self.docker.is_some() != ready.read.docker.is_some()
    }

    /// Has each part go by what `ready` says: the files that say another thing than before.
    pub fn take(&self, ready: Ready) -> Vec<&'static str> {
        let PartsRead {
            watched,
            issues,
            days,
            alerts,
            checks,
            watches,
            room,
            budget,
            deploys,
            docker,
            app: _,
            reviews,
            weekly,
            second_look,
            waits,
            prices,
            starts,
        } = ready.read;
        let limits = docker.zip(self.docker.as_ref());
        let took = [
            (self.watched.take(watched), Setting::Runs),
            (self.issues.take(issues), Setting::Issues),
            (self.days.take(days), Setting::Reader),
            (self.alerts.take(alerts), Setting::Alerts),
            // Each of the two takes its table of the one file.
            (
                self.checks.take(checks) | self.room.take(room),
                Setting::Checks,
            ),
            (self.watches.take(watches), Setting::Watches),
            (self.budget.take(budget), Setting::Budget),
            (self.deploys.take(deploys), Setting::Deploys),
            (
                limits.is_some_and(|(rules, live)| live.take(rules)),
                Setting::Docker,
            ),
            (self.reviews.take(reviews), Setting::Reviews),
            (self.weekly.take(weekly), Setting::Roles),
            (self.second_look.take(second_look), Setting::SecondLook),
            (self.waits.take(waits), Setting::Times),
            (self.prices.take(prices), Setting::Prices),
        ];
        self.starts.take(starts);
        took.into_iter()
            .filter(|(took, _)| *took)
            .map(|(_, setting)| setting.file())
            .collect()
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
