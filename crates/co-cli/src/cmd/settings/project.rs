//! `settings project`: what a Rust repository needs for co's checks, traces and questions.

use std::{
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_command::ghapp::{
    AppConfig,
    AppError,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    ConfigError,
    GitDir,
    Home,
    Repo,
    RunError,
    company::places,
};
use co_ledger::Projects;
use co_review::sets::{
    Questions,
    QuestionsError,
};
use thiserror::Error;

/// How long git may take for an answer.
const GIT: Duration = Duration::from_secs(60);

/// A repository that holds Rust.
pub(crate) struct RustProject {
    repo: Repo,
}

/// Why a folder can't be set up.
#[derive(Debug, Error)]
pub(crate) enum ProjectError {
    /// It is in no clone.
    #[error("{} is in no clone of a repository of GitHub, nor of a `[[repository]]` of company.toml", .0.display())]
    NoClone(PathBuf),
    /// git knows no `Cargo.toml` in it.
    #[error("git knows no Cargo.toml in {}, so there is no Rust to set up", .0.display())]
    NoRust(PathBuf),
    /// git gave no answer.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The folder is not there.
    #[error("{}: {source}", folder.display())]
    Folder {
        /// It.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The projects do not read.
    #[error(transparent)]
    Projects(#[from] ConfigError),
    /// The App's settings do not read.
    #[error(transparent)]
    App(#[from] AppError),
    /// The questions' settings do not read.
    #[error(transparent)]
    Questions(#[from] QuestionsError),
}

/// What a repository has once it is set up.
pub(crate) struct SetUp {
    project: RustProject,
    /// Whether one of the company's projects names it, for which the daemon compiles it.
    compiled: bool,
    /// Whether the company's App reaches it; true for a company without one.
    reached: bool,
    /// Whether the company asks questions about a change.
    asks: bool,
    /// Whether it asks about the ways that lead to a change.
    asks_ways: bool,
}

impl RustProject {
    /// The clone that holds `folder`.
    pub(crate) fn at(
        (folder, home): (&Path, &Home),
        git: &impl CommandRunner,
    ) -> Result<RustProject, ProjectError> {
        let no_clone = || ProjectError::NoClone(folder.to_owned());
        let folder = fs::canonicalize(folder).map_err(|source| ProjectError::Folder {
            folder: folder.to_owned(),
            source,
        })?;
        let dir = GitDir::of(&folder).ok_or_else(no_clone)?;
        let repo = dir.repository(places(), home).ok_or_else(no_clone)?;
        let clone = dir.checkout();
        let crates =
            Command::git(["ls-files", "-z", "--", "Cargo.toml", "*/Cargo.toml"], GIT)
                .cwd(clone);
        if git.run(&crates)?.checked()?.stdout.is_empty() {
            return Err(ProjectError::NoRust(clone.to_owned()));
        }
        Ok(RustProject { repo })
    }

    /// What the settings in `build` give the repository.
    pub(crate) fn set_up(self, build: &Build) -> Result<SetUp, ProjectError> {
        let reached = !AppConfig::named(build)
            || AppConfig::load(build)?
                .installations
                .keys()
                .any(|account| self.repo.is_of(account));
        let compiled = Projects::if_there(build)?
            .is_some_and(|projects| projects.of_repo(&self.repo).next().is_some());
        let questions = Questions::of(build)?;
        Ok(SetUp {
            compiled,
            reached,
            asks: questions.is_some(),
            asks_ways: questions.is_some_and(|questions| questions.asks_ways()),
            project: self,
        })
    }
}

impl SetUp {
    /// Whether nothing is missing.
    pub(crate) fn whole(&self) -> bool {
        self.compiled && self.reached && self.asks && self.asks_ways
    }
}

impl fmt::Display for SetUp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let RustProject { repo } = &self.project;
        writeln!(f, "{repo}")?;
        writeln!(
            f,
            "- checks: `co pr link` names each new free function that takes an object first; nothing to set up"
        )?;
        match self.compiled {
            true => writeln!(
                f,
                "- traces: the daemon compiles its main branch and each pull request; nothing to set up"
            )?,
            false => writeln!(
                f,
                "- traces, missing: build/projects.toml of the company names `{repo}` in no project, so nobody compiles it"
            )?,
        }
        match (self.asks, self.asks_ways) {
            (true, true) => writeln!(
                f,
                "- questions: those of the company's build/questions.toml"
            )?,
            (true, false) => writeln!(
                f,
                "- questions, missing: build/questions.toml of the company has no `[ways]` and no `[traces]`, so nobody is \
                 asked about the traces"
            )?,
            (false, _) => writeln!(
                f,
                "- questions, missing: the company has no build/questions.toml"
            )?,
        }
        if !self.reached {
            writeln!(
                f,
                "- GitHub, missing: build/app.toml names no installation of the App on `{}`, so co hears of no pull \
                 request there",
                repo.owner()
            )?;
        }
        Ok(())
    }
}
