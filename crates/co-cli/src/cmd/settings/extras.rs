//! The parts that a company may add to `co`, each found or off as the part itself is asked where it is used.

use std::{
    fmt,
    fs,
    io,
    path::Path,
};

use co_command::ghapp::AppConfig;
use co_core::{
    Build,
    Home,
    IfThere as _,
    Refusal,
    company::{
        CHECKOUT,
        LAUNCHD_PREFIX,
        PROGRAM_REPOSITORY,
        remote,
    },
};
use co_docker::DockerRules;
use co_memory::{
    Model,
    SearchFiles,
};
use co_run::Lanes;
use co_shown::Site;

use crate::{
    Context,
    cmd::{
        hook::{
            closed::SETTINGS,
            settings::{
                Printed,
                Standings,
            },
        },
        settings::Setting,
        update::swapped::Job,
    },
};

/// How to add each part.
const SECTION: &str = "#add-a-part";

/// A part that `co` does without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The company's repository on GitHub.
    GitHub,
    /// The App that the members act as there.
    App,
    /// The daemon as a job of launchd.
    Job,
    /// The hooks of Claude Code.
    Hooks,
    /// The virtual machine that Docker runs in.
    Docker,
    /// Another machine for builds and tests.
    Server,
    /// The owner's page.
    Page,
    /// The model that `co recall` searches by.
    Model,
}

impl Part {
    const ALL: [Part; 8] = [
        Part::GitHub,
        Part::App,
        Part::Job,
        Part::Hooks,
        Part::Docker,
        Part::Server,
        Part::Page,
        Part::Model,
    ];

    fn name(self) -> &'static str {
        match self {
            Part::GitHub => "GitHub",
            Part::App => "GitHub App",
            Part::Job => "launchd",
            Part::Hooks => "Claude Code's hooks",
            Part::Docker => "Docker",
            Part::Server => "build server",
            Part::Page => "page",
            Part::Model => "model files",
        }
    }

    /// What the company has with it.
    fn brings(self) -> &'static str {
        match self {
            Part::GitHub => "pull requests, their checks and merges there",
            Part::App => "members that act on GitHub under a name of their own",
            Part::Job => "a daemon that starts at each login and whenever it ends",
            Part::Hooks => "messages, cards and checks in each Claude Code session",
            Part::Docker => {
                "a machine for containers that runs only while somebody holds it"
            }
            Part::Server => "builds and tests on another machine",
            Part::Page => "the company in your browser",
            Part::Model => "`co recall` by meaning, not by words alone",
        }
    }

    /// The command that adds it, and the setting that names it where there is one. `model` is that of the search.
    fn added_by(self, model: &Model) -> String {
        match self {
            Part::GitHub => "`gh repo create --private --source . --push`, then its name as `repository` in \
                             build/company.toml"
                .to_owned(),
            Part::App => "`open https://github.com/settings/apps/new`, then its number and key in build/app.toml"
                .to_owned(),
            Part::Job => format!(
                "`launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/{LAUNCHD_PREFIX}.daemon.plist`, once that \
                 file stands"
            ),
            Part::Hooks => format!("`mkdir -p .claude && bin/co hook settings > {SETTINGS}`"),
            Part::Docker => "`brew install colima docker`, then build/docker.toml".to_owned(),
            Part::Server => "its folder as `machine` under `[leaves]` in build/lanes.toml".to_owned(),
            Part::Page => format!(
                "a clone of the page's repository beside this one, as https://github.com/{PROGRAM_REPOSITORY}#open-its-page \
                 says, then `[site]` in build/page.toml"
            ),
            Part::Model => format!("`{}`", model.fetch()),
        }
    }

    /// Whether the company of `ctx`, whose settings `build` holds, has it.
    fn found(
        self,
        ctx: &Context<'_>,
        build: &Build,
        main: &Path,
    ) -> Result<bool, Refusal> {
        Ok(match self {
            Part::GitHub => remote(),
            Part::App => AppConfig::named(build),
            Part::Job => Job::Daemon.loaded(ctx.company.env()),
            Part::Hooks => Part::hooks(build, main)
                .map_err(|e| Refusal::new(format!("{SETTINGS}: {e}")))?,
            Part::Docker => DockerRules::of(build)?.is_some(),
            Part::Server => Lanes::of(build)?.machine().is_some(),
            Part::Page => {
                let file = build.path().join(Setting::Page.file());
                file.try_exists()
                    .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?
                    && Site::of(build)?.is_some()
            }
            Part::Model => {
                let home: &Home = ctx.company.home()?;
                SearchFiles::of(Model::of(build)?, home, main).stands()
            }
        })
    }

    /// Whether each hook that `co hook settings` prints stands in the checkout `main`.
    fn hooks(build: &Build, main: &Path) -> io::Result<bool> {
        let Some(text) = fs::read_to_string(main.join(SETTINGS)).if_there()? else {
            return Ok(false);
        };
        let standings = serde_json::from_str::<Standings>(&text)?;
        let off = standings.off;
        let stand = standings.all();
        let printed = Printed::of(build, &CHECKOUT).map_err(io::Error::other)?;
        Ok(!off
            && printed
                .iter()
                .all(|own| stand.iter().any(|hook| own.is(hook))))
    }
}

/// Each part, and whether the company has it, or why nobody can tell.
pub(crate) struct Extras {
    parts: Vec<(Part, Result<bool, Refusal>)>,
    /// The model of the search by meaning.
    model: Model,
}

impl Extras {
    /// The parts of the company of `ctx`, whose checkout `main` holds the settings `build`.
    pub(crate) fn of(ctx: &Context<'_>, build: &Build, main: &Path) -> Extras {
        let parts = Part::ALL.map(|part| (part, part.found(ctx, build, main)));
        Extras {
            parts: parts.into(),
            // Settings that do not read are told at their part.
            model: Model::of(build).unwrap_or_default(),
        }
    }
}

impl fmt::Display for Extras {
    /// A line for each part.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (part, found) in &self.parts {
            let (name, brings) = (part.name(), part.brings());
            match found {
                Ok(true) => writeln!(f, "{name}: found: {brings}")?,
                Ok(false) => writeln!(
                    f,
                    "{name}: off. It brings {brings}: {}",
                    part.added_by(&self.model)
                )?,
                Err(why) => writeln!(f, "{name}: unknown: {why}")?,
            }
        }
        match self
            .parts
            .iter()
            .all(|(_, found)| matches!(found, Ok(true)))
        {
            true => Ok(()),
            false => writeln!(
                f,
                "How to add a part: https://github.com/{PROGRAM_REPOSITORY}{SECTION}"
            ),
        }
    }
}
