//! `settings`: the files of the company's `build/`, each read as the services, the hooks and the launchers read it, and
//! `settings check`: what they and the company's texts must say.

pub mod check;
mod checkout;
mod commands;
mod expected;
mod extras;
pub mod follow;
pub mod head;
pub mod kept;
pub mod older;
mod own_main;
mod project;
pub mod staff;

use std::{
    collections::BTreeMap,
    error::Error,
    fmt,
    fs,
    io::{
        self,
        Write as _,
    },
    path::PathBuf,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_adapters::config::HarnessToml;
use co_command::{
    aws::AwsAccounts,
    ghapp::AppConfig,
    laid::{
        Installed,
        Laid,
        Places,
        Unlike,
    },
    lock::LockFolder,
    names::NamesFile,
};
use co_core::{
    Acts,
    Approvals,
    Build,
    Config,
    ConfigError,
    Positions,
    Refusal,
    Replace as _,
    SettingsReader,
    SettingsStamp,
    SwitchPosition,
    Switches as _,
    System,
    company::claude_env,
};
use co_disk::DiskRules;
use co_docker::DockerRules;
use co_github::{
    Runnable as _,
    Searched as _,
    SecondLook,
};
use co_ledger::{
    Consent,
    Guide,
    Projects,
    times::Times,
};
use co_lints::{
    KeptRules,
    LintRules,
};
use co_memory::config::MemoryToml;
use co_messages::{
    button::Buttons,
    queue::QueueCheck,
};
use co_reader::ReaderToml;
use co_research::ResearchToml;
use co_review::{
    outside::OutsideCalls,
    scope::Scopes,
    sets::{
        QuestionSets,
        Questions,
    },
    shape::ShapeToml,
};
use co_run::{
    Lanes,
    Runners,
};
use co_server::ServerTable;
use co_shown::{
    PageFile,
    PageList,
    PageLook,
};
use co_slack::SlackSettings;
use co_staff::servers::WakeServers;
use co_store::{
    exchanges::Exchanges,
    fresh_reviews::FreshReviews,
    hooks::{
        HookFolder,
        Laying,
    },
    roster::Sizes,
};
use co_usage::prices::{
    self,
    Prices,
};
use co_watch::{
    alertwatch::AlertSource,
    checks::Check,
    deploys::DeployRow,
    hook::IssueWatch,
    pace::Budget,
    unreleased::{
        Switched,
        Unreleased,
    },
    watched::WatchedRows,
    watches::Watch,
    weekly::WeeklyRuns,
};
use co_web::{
    WebPage,
    sample,
};
use thiserror::Error;

use self::{
    check::Found,
    own_main::OWN,
    project::Project,
    staff::StaffRoll,
};
use crate::{
    Checked,
    Command,
    Context,
    NO,
    cmd::{
        daemon::copies::{
            CopyUse,
            StateCopies,
        },
        hook::{
            settings::SETTINGS,
            shelltoml::ShellToml,
            triggers::Table,
            unlisted::AsksToml,
        },
        lock::Gaps,
        msg::Print,
        settings::extras::Extras,
        update::version::Trials,
    },
};

/// `co settings`: reads every setting, and prints those the services read at their start, one name a line, as
/// `co update` asks for them. Standard error then says of each part that a company may add whether it is found, and how
/// to add it.
#[derive(Debug, Args)]
pub struct SettingsArgs {
    #[command(subcommand)]
    alone: Option<Alone>,
}

/// One part of the settings.
#[derive(Debug, Subcommand)]
enum Alone {
    /// Read who does each act on GitHub from a folder, and whether each program it names can run there, as `co update`
    /// does before it puts it beside the program.
    Acts {
        /// The folder of `acts.toml`.
        folder: PathBuf,
    },
    /// Read a checkout's settings and texts, ask them each line of `build/expected.toml`, and list all that is wrong.
    Check {
        /// The checkout; without it the main one.
        folder: Option<PathBuf>,
    },
    /// Lay the launcher, the git shim, git's hooks and their settings, and the sandbox of Slack in a checkout where
    /// another text stands or none, each by a rename over the old file; print each it laid. Where origin has no branch
    /// `main` and `company.toml` names none, it writes origin's default branch there.
    Lay {
        /// The checkout; without it the main one.
        folder: Option<PathBuf>,
        /// Lay the hooks that git runs in the checkout's repository instead, as `co update` does once the program
        /// serves; somebody's own hook stays, and is told.
        #[arg(long)]
        hooks: bool,
        /// Lay the lock that `[lock]` of the checkout's `shell.toml` describes in the home of this user instead; it ends
        /// with 1 where something that the table closes can still be read, and names it.
        #[arg(long, conflicts_with = "hooks")]
        lock: bool,
    },
    /// Say what a repository of Rust, TypeScript or Solidity has of the lints, the call paths and the questions, and the
    /// command that brings what this machine lacks; it changes no file, and ends with 3 where something is missing.
    Project {
        /// A clone of the repository; without it the one it is run in.
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Write into a checkout's `.claude/settings.json` the stamp by which a session says which settings it runs with; its
    /// `env` has the place, `"CO_SETTINGS_STAMP": ""`.
    Stamp {
        /// The checkout; without it the folder it is run in.
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Read the owner's page from a folder, whole, as `co page` does at its start, and compare the answers it was built
    /// for with this program's.
    Web {
        /// The folder of `page.json`.
        folder: PathBuf,
    },
}

impl Command for SettingsArgs {
    /// It reads only the settings, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Reads each file from the main checkout, then prints its name where a change of it restarts the services; the
    /// first that does not read is the refusal. A switch that a file leaves out, and a key that waits for a later version, is told on standard error: `co update`
    /// reads the names.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if let Some(Alone::Check { folder }) = self.alone {
            let mut found = Found::at(
                &folder.map_or_else(|| ctx.company.main_checkout(), Ok)?,
                ctx.company.home()?,
                ctx.company.env(),
                &StaffRoll::of_place(&ctx.company),
            )?;
            // Outside a company no daemon keeps copies.
            if let Ok(state) = ctx.company.state_dir() {
                found.paths(&StateCopies::of(state).at(CopyUse::Names));
            }
            ctx.out.print(&found)?;
            return Ok(match found.wrong().is_empty() {
                true => ExitCode::SUCCESS,
                false => ExitCode::from(NO),
            });
        }
        if let Some(Alone::Stamp { folder }) = self.alone {
            let file = folder.join(SETTINGS);
            let refused = |why: &dyn fmt::Display| {
                Refusal::new(format!("co settings stamp: {}: {why}", file.display()))
            };
            let text = fs::read_to_string(&file).map_err(|e| refused(&e))?;
            let stamp = SettingsStamp::of(&text);
            let stamped = stamp.put(&text).ok_or_else(|| {
                refused(&format!(
                    "its `env` has no place for the stamp: add `\"{}\": \"\"`",
                    SettingsStamp::VARIABLE
                ))
            })?;
            if stamped != text {
                file.replace_with(stamped.as_bytes())
                    .map_err(|e| refused(&e))?;
            }
            ctx.out.print(format_args!("{stamp}\n"))?;
            return Ok(ExitCode::SUCCESS);
        }
        if let Some(Alone::Lay {
            folder,
            hooks,
            lock,
        }) = self.alone
        {
            let root = folder.map_or_else(|| ctx.company.main_checkout(), Ok)?;
            let refused = |e: &dyn Error| Refusal::new(format!("co settings lay: {e}"));
            if lock {
                let shell = ShellToml::of(&Build::at(root.join("build")))
                    .map_err(|e| refused(&e))?;
                let Some(lock) = shell.lock else {
                    return Err(Refusal::new(
                        "co settings lay: build/shell.toml has no `[lock]`",
                    ));
                };
                let parts =
                    LockFolder::of(ctx.company.home()?).map_err(|e| refused(&e))?;
                if lock.own.is_some() {
                    let harness = HarnessToml::if_there(&Build::at(root.join("build")))
                        .map_err(|e| refused(&e))?;
                    let home = parts.home();
                    let (works, programs) = (harness.works(home), harness.programs(home));
                    if let Some(fault) = lock.own_fault(home, &works, &programs) {
                        return Err(refused(&fault));
                    }
                }
                let (standing, said) = lock
                    .clone()
                    .standing(parts.home())
                    .map_err(|e| refused(&e))?;
                parts.lay(&standing).map_err(|e| refused(&e))?;
                ctx.out
                    .print(format_args!("{}\n", parts.script().display()))?;
                for remark in &said {
                    writeln!(io::stderr(), "co settings lay: {remark}").ok();
                }
                if let Some(idle) = parts.idle(&lock).map_err(|e| refused(&e))? {
                    writeln!(io::stderr(), "co settings lay: {idle}").ok();
                }
                let gone = parts.gone(&lock).map_err(|e| refused(&e))?;
                for gone in &gone {
                    writeln!(io::stderr(), "co settings lay: {gone}").ok();
                }
                let gaps = Gaps::of(ctx, Some(&lock), &parts)?;
                for line in gaps.lines() {
                    writeln!(io::stderr(), "co settings lay: {line}").ok();
                }
                let laid = parts.changed_at(&standing).map_err(|e| refused(&e))?;
                for line in ctx.company.older(laid.try_into().map_err(|e| refused(&e))?) {
                    writeln!(io::stderr(), "co settings lay: {line}").ok();
                }
                return Ok(match gaps.is_empty() && gone.is_empty() {
                    true => ExitCode::SUCCESS,
                    false => ExitCode::FAILURE,
                });
            }
            if !hooks {
                match own_main::named(&root, ctx.company.env()) {
                    Ok(None) => {}
                    Ok(Some(main)) => {
                        ctx.out.print(format_args!("{OWN}\n"))?;
                        writeln!(
                            io::stderr(),
                            "co settings lay: {OWN} names origin's default branch, {main}, now: commit it"
                        )
                        .ok();
                    }
                    Err(e) => {
                        writeln!(io::stderr(), "co settings lay: the main branch: {e}")
                            .ok();
                    }
                }
            }
            let places = Places::at(
                &root,
                ShellToml::folders(&Build::at(root.join("build"))).below_home(),
            )
            .map_err(|e| refused(&e))?;
            if !hooks {
                for laid in Laid::ALL {
                    if let Some(wanting) = laid.wants(&places) {
                        writeln!(io::stderr(), "co settings lay: {laid}: {wanting}").ok();
                        continue;
                    }
                    match laid.lay(&root, &places).map_err(|e| refused(&e))? {
                        Laying::Stood => {}
                        Laying::Laid => ctx.out.print(format_args!("{laid}\n"))?,
                        Laying::Someone(_) => {
                            writeln!(
                                io::stderr(),
                                "co settings lay: {laid}: {}",
                                Unlike::Program
                            )
                            .ok();
                        }
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            let folder =
                HookFolder::at(&root, ctx.company.env()).map_err(|e| refused(&e))?;
            for hook in Installed::of(&root).map_err(|e| refused(&e))? {
                match hook.lay(&folder, &places).map_err(|e| refused(&e))? {
                    Laying::Stood => {}
                    Laying::Laid => ctx.out.print(format_args!(
                        "{}\n",
                        folder.path(hook.name()).display()
                    ))?,
                    Laying::Someone(path) => {
                        writeln!(
                            io::stderr(),
                            "co settings lay: {} is somebody's own hook, so co lays none there",
                            path.display()
                        )
                        .ok();
                    }
                }
            }
            return Ok(ExitCode::SUCCESS);
        }
        let main = ctx.company.main_checkout()?;
        let build = Build::at(main.join("build"));
        match self.alone {
            Some(Alone::Project { folder }) => {
                let refused =
                    |e: &dyn Error| Refusal::new(format!("co settings project: {e}"));
                let home = ctx.company.records_home()?;
                let set_up = Project::at(
                    &folder,
                    (&home, ctx.company.home()?),
                    &System::default(),
                )
                .map_err(|e| refused(&e))?
                .set_up(&build)
                .map_err(|e| refused(&e))?;
                ctx.out.print(&set_up)?;
                return Ok(match set_up.whole() {
                    true => ExitCode::SUCCESS,
                    false => ExitCode::from(NO),
                });
            }
            Some(Alone::Acts { folder }) => {
                let refused =
                    |e: &dyn Error| Refusal::new(format!("co settings acts: {e}"));
                let acts = Acts::of(&folder, &build).map_err(|e| refused(&e))?;
                for program in acts.programs() {
                    program.ready(&folder).map_err(|e| refused(&e))?;
                }
                for searched in acts.program().path.iter().flatten() {
                    searched.ready().map_err(|e| refused(&e))?;
                }
                return Ok(ExitCode::SUCCESS);
            }
            Some(Alone::Web { folder }) => {
                let refused =
                    |e: &dyn Error| Refusal::new(format!("co settings web: {e}"));
                WebPage::read(&folder).map_err(|e| refused(&e))?;
                match sample::compared(&folder).map_err(|e| refused(&e))? {
                    0 => ctx
                        .out
                        .print("the page keeps no copy of the samples, so no answer was compared\n")?,
                    answers => ctx
                        .out
                        .print(format_args!("{answers} answers have every field that the page reads\n"))?,
                }
                return Ok(ExitCode::SUCCESS);
            }
            Some(Alone::Check { .. } | Alone::Lay { .. } | Alone::Stamp { .. })
            | None => {}
        }
        for setting in Setting::ALL {
            setting.read(&build).map_err(|e| {
                Refusal::new(format!("co settings: build/{setting}: {e}"))
            })?;
            let unsaid = setting.unsaid(&build).map_err(|e| {
                Refusal::new(format!("co settings: build/{setting}: {e}"))
            })?;
            for switch in unsaid {
                writeln!(
                    io::stderr(),
                    "co settings: build/{setting} does not say `{switch}`, so it is off"
                )
                .ok();
            }
            let waiting = build
                .waiting(setting.file(), SettingsReader::here())
                .map_err(|e| {
                    Refusal::new(format!("co settings: build/{setting}: {e}"))
                })?;
            for key in waiting.passed {
                writeln!(
                    io::stderr(),
                    "co settings: build/{setting}: passed over {key}"
                )
                .ok();
            }
            for key in waiting.over {
                writeln!(
                    io::stderr(),
                    "co settings: build/{setting}: this version knows {key}, so its line under [newer] can go"
                )
                .ok();
            }
            if setting.when_read() != Read::AtEachUse {
                ctx.out.print(format_args!("{setting}\n"))?;
            }
        }
        let refused =
            |e: &dyn Error| Refusal::new(format!("co settings: build/company.toml: {e}"));
        let approvals = Config::load(&build).map_err(|e| refused(&e))?.approvals;
        SecretValue::none_in(claude_env(), &approvals).map_err(|e| refused(&e))?;
        // Beside the names, which `co update` reads.
        write!(io::stderr(), "{}", Extras::of(ctx, &build, &main)).ok();
        Ok(ExitCode::SUCCESS)
    }
}

/// A variable of `[claude] env` whose value has the shape of a credential, by its name alone.
#[derive(Debug, Error)]
#[error("the value of {0} in `env` under `[claude]` looks like a credential")]
struct SecretValue(String);

impl SecretValue {
    /// Refuses the first variable of `env` with such a value.
    fn none_in(
        env: &BTreeMap<String, String>,
        approvals: &Approvals,
    ) -> Result<(), SecretValue> {
        let secret = env
            .iter()
            .find(|(_, value)| approvals.note_secret(value).is_some());
        secret.map_or(Ok(()), |(name, _)| Err(SecretValue(name.clone())))
    }
}

/// A file of `build/` a new version of which must read before anybody meets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Who does each act on GitHub.
    Acts,
    /// The clusters and alerts of the site alerts.
    Alerts,
    /// The GitHub App.
    App,
    /// Who approves and merges, and what a secret looks like.
    Approvals,
    /// Whose replies to the owner a judge reads.
    Asks,
    /// The AWS accounts a member gets sessions of.
    Aws,
    /// Where the weekly budget's use is read.
    Budget,
    /// What the acts behind the page's buttons do.
    Buttons,
    /// The company's own checks.
    Checks,
    /// The lists whose new entries need a yes.
    Consents,
    /// The workflows whose runs deploy something.
    Deploys,
    /// What may go from the machine's disk.
    Disk,
    /// The virtual machine Docker runs in.
    Docker,
    /// Whose chats change their conversation by an exchange of its content.
    Exchange,
    /// How long the cache holds a conversation, and when its summary is asked for.
    Fresh,
    /// The members that run another vendor's program.
    Harness,
    /// The issues somebody is told of.
    Issues,
    /// How strong each check that a repository keeps is.
    Kept,
    /// What the machine's queue of builds and tests may start.
    Lanes,
    /// What the members never take.
    Limits,
    /// What each lint does with what it finds.
    Lints,
    /// Whether a note goes through `co memory propose` alone.
    Memory,
    /// The files whose own words are no names of the company, and what to write in place of a word.
    Names,
    /// Where the notes' small tasks go, and the tasks whose texts stay with their members.
    Notes,
    /// The questions about calls to other services.
    Outside,
    /// What the owner's page never shows.
    Page,
    /// What each model's tokens cost, beside the shipped list prices.
    Prices,
    /// The repositories of each project.
    Projects,
    /// The questions about a whole change.
    Questions,
    /// The model that reads a report.
    Reader,
    /// The company's own texts that `co recall` searches.
    Recall,
    /// Where `co research` keeps its researches, and what they may cost.
    Research,
    /// The task that takes the review requests.
    Reviews,
    /// Who reads a request again after a push.
    SecondLook,
    /// The roles, for their weekly runs.
    Roles,
    /// The task routes, read with the approvals.
    Routing,
    /// The workflows whose runs are watched.
    Runs,
    /// What a change touches, by its lines.
    Scopes,
    /// What the rented machine for builds and tests has.
    Server,
    /// The question about the design of a new feature.
    Shape,
    /// The members whose containers get a label, the paths no Bash line may name, and the lock of macOS.
    Shell,
    /// The sizes of the company.
    Sizes,
    /// Who may ask and give tasks through the application in Slack, and what an answer may draw on and cost.
    Slack,
    /// How the runners of tests print how many ran.
    Tests,
    /// How long a row may take, by its points.
    Times,
    /// The hints a session gets at a certain command or output.
    Triggers,
    /// Why each switch that is off is off, and who turns it on.
    Unreleased,
    /// How a version of `co` is tried, and looked at once it serves.
    Version,
    /// The tool servers of a woken member.
    Wake,
    /// What the daemon watches by programs of the company's.
    Watches,
}

/// When `co daemon` reads a change of a setting. Another service reads each at its start alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// It reads the file at each use.
    AtEachUse,
    /// It takes it with the others of this kind, as one set, once `co update` asks; it asks for a start where one of them
    /// changes what the process is built on.
    AsItRuns,
    /// It reads the file at its start alone, so a change takes a new start.
    AtTheStart,
}

impl Setting {
    /// Every one of them.
    pub const ALL: [Setting; 50] = [
        Setting::Acts,
        Setting::Alerts,
        Setting::App,
        Setting::Approvals,
        Setting::Asks,
        Setting::Aws,
        Setting::Budget,
        Setting::Buttons,
        Setting::Checks,
        Setting::Consents,
        Setting::Deploys,
        Setting::Disk,
        Setting::Docker,
        Setting::Exchange,
        Setting::Fresh,
        Setting::Harness,
        Setting::Issues,
        Setting::Kept,
        Setting::Lanes,
        Setting::Limits,
        Setting::Lints,
        Setting::Memory,
        Setting::Names,
        Setting::Notes,
        Setting::Outside,
        Setting::Page,
        Setting::Prices,
        Setting::Projects,
        Setting::Questions,
        Setting::Reader,
        Setting::Recall,
        Setting::Research,
        Setting::Reviews,
        Setting::Roles,
        Setting::Routing,
        Setting::Runs,
        Setting::Scopes,
        Setting::SecondLook,
        Setting::Server,
        Setting::Shape,
        Setting::Shell,
        Setting::Sizes,
        Setting::Slack,
        Setting::Tests,
        Setting::Times,
        Setting::Triggers,
        Setting::Unreleased,
        Setting::Version,
        Setting::Wake,
        Setting::Watches,
    ];

    /// Its file in `build/`.
    pub fn file(self) -> &'static str {
        match self {
            Setting::Acts => "acts/acts.toml",
            Setting::Alerts => "alerts.toml",
            Setting::App => "app.toml",
            Setting::Approvals => "approvals.toml",
            Setting::Asks => "asks.toml",
            Setting::Aws => "aws.toml",
            Setting::Budget => "budget.toml",
            Setting::Buttons => "buttons.toml",
            Setting::Checks => "checks.toml",
            Setting::Consents => "consents.toml",
            Setting::Deploys => "deploys.toml",
            Setting::Disk => "disk.toml",
            Setting::Docker => "docker.toml",
            Setting::Exchange => Exchanges::FILE,
            Setting::Fresh => "fresh.toml",
            Setting::Harness => "harness.toml",
            Setting::Issues => "issues.toml",
            Setting::Kept => KeptRules::FILE,
            Setting::Lanes => "lanes.toml",
            Setting::Limits => "limits.toml",
            Setting::Lints => "lints.toml",
            Setting::Memory => "memory.toml",
            Setting::Names => "names.toml",
            Setting::Notes => "notes.toml",
            Setting::Outside => "outside.toml",
            Setting::Page => "page.toml",
            Setting::Prices => prices::FILE,
            Setting::Projects => "projects.toml",
            Setting::Questions => "questions.toml",
            Setting::Reader => "reader.toml",
            Setting::Recall => "recall.toml",
            Setting::Research => ResearchToml::FILE,
            Setting::Reviews => "reviews.toml",
            Setting::SecondLook => SecondLook::FILE,
            Setting::Roles => "roles.toml",
            Setting::Routing => "routing.toml",
            Setting::Runs => "runs.toml",
            Setting::Scopes => "scopes.toml",
            Setting::Server => "server.toml",
            Setting::Shape => "shape.toml",
            Setting::Shell => "shell.toml",
            Setting::Sizes => Sizes::FILE,
            Setting::Slack => "slack.toml",
            Setting::Tests => "tests.toml",
            Setting::Times => "times.toml",
            Setting::Triggers => "triggers.toml",
            Setting::Unreleased => Unreleased::FILE,
            Setting::Version => "version.toml",
            Setting::Wake => "wake.toml",
            Setting::Watches => "watches.toml",
        }
    }

    /// When `co daemon` reads a change of it.
    pub fn when_read(self) -> Read {
        match self {
            Setting::Asks
            | Setting::Aws
            | Setting::Buttons
            | Setting::Consents
            | Setting::Disk
            | Setting::Exchange
            | Setting::Fresh
            | Setting::Harness
            | Setting::Kept
            | Setting::Lanes
            | Setting::Lints
            | Setting::Memory
            | Setting::Names
            | Setting::Outside
            | Setting::Projects
            | Setting::Questions
            | Setting::Recall
            | Setting::Research
            | Setting::Scopes
            | Setting::Server
            | Setting::Shape
            | Setting::Shell
            | Setting::Sizes
            | Setting::Slack
            | Setting::Tests
            | Setting::Triggers
            | Setting::Unreleased
            | Setting::Wake => Read::AtEachUse,
            Setting::Alerts
            | Setting::App
            | Setting::Approvals
            | Setting::Budget
            | Setting::Checks
            | Setting::Deploys
            | Setting::Docker
            | Setting::Issues
            | Setting::Limits
            | Setting::Notes
            | Setting::Page
            | Setting::Prices
            | Setting::Reader
            | Setting::Reviews
            | Setting::Roles
            | Setting::Routing
            | Setting::Runs
            | Setting::SecondLook
            | Setting::Times
            | Setting::Version
            | Setting::Watches => Read::AsItRuns,
            Setting::Acts => Read::AtTheStart,
        }
    }

    /// Whether the services start only with the file there, or a command refuses without it; without another one, its
    /// duty alone does not run.
    fn needed(self) -> bool {
        matches!(
            self,
            Setting::Approvals
                | Setting::Harness
                | Setting::Lanes
                | Setting::Limits
                | Setting::Lints
                | Setting::Memory
                | Setting::Notes
                | Setting::Projects
                | Setting::Routing
                | Setting::Triggers
        )
    }

    /// Whether `build` holds its file.
    fn is_there(self, build: &Build) -> io::Result<bool> {
        build.path().join(self.file()).try_exists()
    }

    /// The switches of the file in `build`, as the type tells them that it is read into. None for a file that is not there,
    /// without which all that it sets is off, but for one whose type starts with a switch on.
    fn switches(self, build: &Build) -> Result<Option<Positions>, Box<dyn Error>> {
        if self != Setting::SecondLook && !self.is_there(build)? {
            return Ok(None);
        }
        Ok(Some(match self {
            Setting::Approvals => Config::load(build)?.approvals.merge.switches(),
            Setting::Disk => DiskRules::of(build)?.switches(),
            Setting::Exchange => {
                return Ok(Exchanges::of(build)?.map(|exchange| exchange.switches()));
            }
            Setting::Fresh => {
                return Ok(FreshReviews::of(build)?.map(|fresh| fresh.switches()));
            }
            Setting::Lanes => Lanes::of(build)?.switches(),
            Setting::Lints => LintRules::of(build)?.switches(),
            Setting::Memory => MemoryToml::of(build)?.switches(),
            Setting::Outside => {
                return Ok(OutsideCalls::of(build)?.map(|outside| outside.switches()));
            }
            Setting::Page => PageFile::of(build)?.switches(),
            Setting::Questions => {
                return Ok(QuestionSets::written(build)?.map(|sets| sets.switches()));
            }
            Setting::Reader => ReaderToml::of(build)?.switches(),
            Setting::Reviews => build.review_length()?.switches(),
            Setting::Routing => Config::load(build)?.routing.switches(),
            Setting::SecondLook => SecondLook::of(build)?.switches(),
            Setting::Shell => ShellToml::of(build)?.switches(),
            Setting::Slack => build.read::<SlackSettings>(self.file())?.switches(),
            Setting::Triggers => Table::of(build)?.switches(),
            Setting::Version => Trials::of(build)?.switches(),
            // None of these has a switch. Nothing notices the first one that comes into a file here, so whoever adds it gives
            // the file's type its `Switches`.
            Setting::Acts
            | Setting::Alerts
            | Setting::App
            | Setting::Asks
            | Setting::Aws
            | Setting::Budget
            | Setting::Buttons
            | Setting::Checks
            | Setting::Consents
            | Setting::Deploys
            | Setting::Docker
            | Setting::Server
            | Setting::Harness
            | Setting::Issues
            | Setting::Kept
            | Setting::Limits
            | Setting::Names
            | Setting::Notes
            | Setting::Prices
            | Setting::Projects
            | Setting::Recall
            | Setting::Research
            | Setting::Roles
            | Setting::Runs
            | Setting::Scopes
            | Setting::Shape
            | Setting::Sizes
            | Setting::Watches
            | Setting::Tests
            | Setting::Times
            | Setting::Unreleased
            | Setting::Wake => Vec::new(),
        }))
    }

    /// The switches that the file in `build` leaves out and so keeps off; none for a file that is not there, whose duty does
    /// not run.
    pub fn unsaid(self, build: &Build) -> Result<Vec<String>, Box<dyn Error>> {
        if !self.is_there(build)? {
            return Ok(Vec::new());
        }
        let switches = self.switches(build)?.unwrap_or_default();
        let off = switches
            .into_iter()
            .filter(|(_, stands)| *stands == SwitchPosition::Off);
        let mut off = off.map(|(key, _)| key).peekable();
        if off.peek().is_none() {
            return Ok(Vec::new());
        }
        let said: toml::Table = build.read(self.file())?;
        let is_said = |key: &String| {
            let mut parts = key.split('.');
            let first = parts.next().and_then(|part| said.get(part));
            first
                .and_then(|first| {
                    parts.try_fold(first, |above, part| above.as_table()?.get(part))
                })
                .is_some()
        };
        Ok(off.filter(|key| !is_said(key)).collect())
    }

    /// How each switch stands in the files of `build`, and why a file that is there does not tell.
    pub fn switched(build: &Build) -> (Switched, Vec<String>) {
        let mut switched = Switched::default();
        let mut unread = Vec::new();
        for setting in Setting::ALL {
            let told = setting
                .switches(build)
                .and_then(|switches| Ok((switches, setting.is_there(build)?)));
            match told {
                Ok((Some(switches), true)) => switched.add(setting.file(), switches),
                Ok((Some(switches), false)) => {
                    switched.add_without_file(setting.file(), switches);
                }
                Ok((None, _)) => {}
                Err(error) => unread.push(format!("build/{setting}: {error}")),
            }
        }
        (switched, unread)
    }

    /// Reads the file in `build` as the services do. One that is not there is refused only where they need it.
    pub fn read(self, build: &Build) -> Result<(), Box<dyn Error>> {
        if !self.needed() && !self.is_there(build)? {
            return Ok(());
        }
        match self {
            Setting::Acts => drop(Acts::of(&build.path().join("acts"), build)?),
            Setting::Alerts => drop(AlertSource::of(build)?),
            Setting::App => drop(AppConfig::load(build)?),
            Setting::Approvals => drop(Config::load(build)?),
            Setting::Routing | Setting::Scopes => {
                Scopes::check(build, &Config::load(build)?.routing)?
            }
            Setting::Asks => drop(AsksToml::of(build)?),
            Setting::Aws => drop(AwsAccounts::of(build)?),
            Setting::Budget => drop(Budget::of(build)?),
            Setting::Buttons => drop(Buttons::of(build)?),
            Setting::Checks => drop(Check::all(build)?),
            Setting::Watches => drop(Watch::all(build)?),
            Setting::Consents => Consent::check(build, &Config::load(build)?.routing)?,
            Setting::Deploys => drop(DeployRow::all(build)?),
            Setting::Disk => drop(DiskRules::of(build)?),
            Setting::Docker => drop(DockerRules::of(build)?),
            Setting::Exchange => {
                if let Some(set) = Exchanges::of(build)? {
                    set.beginning(build)?;
                }
            }
            Setting::Fresh => {
                FreshReviews::of(build)?;
            }
            Setting::Harness => drop(HarnessToml::of(build)?),
            Setting::Issues => drop(IssueWatch::all(build)?),
            Setting::Kept => drop(KeptRules::of(build)?),
            Setting::Lanes => drop(Lanes::of(build)?),
            Setting::Limits => drop(build.limits()?),
            Setting::Lints => drop(LintRules::of(build)?),
            Setting::Memory => MemoryToml::of(build).map(|_| ())?,
            Setting::Names => drop(NamesFile::of(build)?),
            Setting::Notes => drop(build.closed_tasks()?),
            Setting::Outside => drop(OutsideCalls::of(build)?),
            Setting::Page => {
                PageList::of(build)?;
                PageLook::of(build)?;
            }
            Setting::Prices => drop(Prices::of(build)?),
            Setting::Projects => drop(Projects::of(build)?),
            Setting::Questions => drop(Questions::of(build)?),
            Setting::Reader => drop(ReaderToml::of(build)?),
            Setting::Recall => drop(Guide::all(build)?),
            Setting::Research => drop(ResearchToml::of(build)?),
            Setting::Reviews => ConfigError::unless_known(
                "importance in skip_rounds of reviews.toml",
                &build.skipped_rounds()?,
                Config::load(build)?.routing.importance.keys(),
            )?,
            Setting::SecondLook => drop(SecondLook::of(build)?),
            Setting::Roles => drop(WeeklyRuns::schedules(build)?),
            Setting::Runs => drop(WatchedRows::of(build)?),
            Setting::Server => drop(ServerTable::of(build)?),
            Setting::Shape => drop(ShapeToml::of(build)?),
            Setting::Shell => drop(ShellToml::of(build)?),
            Setting::Sizes => drop(Sizes::of(build)?),
            Setting::Slack => drop(build.read::<SlackSettings>(self.file())?),
            Setting::Tests => drop(Runners::of(build)?),
            Setting::Times => drop(Times::of(build)?),
            Setting::Triggers => Table::of(build)?.builds()?,
            Setting::Unreleased => drop(Unreleased::of(build)?),
            Setting::Version => drop(Trials::of(build)?),
            Setting::Wake => drop(WakeServers::of(build)?),
        }
        Ok(())
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.file())
    }
}
