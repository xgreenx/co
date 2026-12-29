//! `settings project`: what a repository gets of co's lints, call paths and questions, and what it lacks.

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

use co_callers::{
    Compiler,
    Files,
    Language,
    NoPart,
    ScriptPrograms,
};
use co_command::ghapp::{
    AppConfig,
    AppError,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    GitDir,
    Home,
    Repo,
    RunError,
    Sha,
    company::places,
};
use co_review::sets::{
    Questions,
    QuestionsError,
};
use co_run::{
    KeptPrograms,
    Pinned,
};
use thiserror::Error;

/// How long git may take for an answer.
const GIT: Duration = Duration::from_secs(60);

/// A repository with code that co reads.
pub(crate) struct Project {
    repo: Repo,
    languages: Vec<Read>,
}

/// A language of a repository.
struct Read {
    language: Language,
    /// What this machine lacks to read it, a sentence each without its full stop.
    lacks: Vec<String>,
}

/// Why a folder can't be set up.
#[derive(Debug, Error)]
pub(crate) enum ProjectError {
    /// It is in no clone.
    #[error("{} is in no clone of a repository of GitHub, nor of a `[[repository]]` of company.toml", .0.display())]
    NoClone(PathBuf),
    /// Its newest commit holds none.
    #[error(
        "the newest commit in {} holds no Cargo.toml, no script below a package.json or a tsconfig.json and no contract, so there \
         is nothing to set up",
        .0.display()
    )]
    NoCode(PathBuf),
    /// Its code does not read.
    #[error(transparent)]
    Code(#[from] NoPart),
    /// git named no commit.
    #[error("git names no commit in {}", .0.display())]
    NoCommit(PathBuf),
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
    /// The App's settings do not read.
    #[error(transparent)]
    App(#[from] AppError),
    /// The questions' settings do not read.
    #[error(transparent)]
    Questions(#[from] QuestionsError),
}

/// What a repository has once it is set up.
pub(crate) struct SetUp {
    project: Project,
    /// Whether the company's App reaches it; true for a company without one.
    reached: bool,
    /// Whether the company asks questions about a change.
    asks: bool,
    /// Whether it asks about the ways that lead to a change.
    asks_ways: bool,
}

impl Project {
    /// The clone that holds `folder`, by its newest commit. Below `home` lie the places that co keeps itself, and below
    /// `programs` those that read code.
    pub(crate) fn at(
        folder: &Path,
        (home, programs): (&Home, &Home),
        git: &impl CommandRunner,
    ) -> Result<Project, ProjectError> {
        let no_clone = || ProjectError::NoClone(folder.to_owned());
        let of_folder = |folder: &Path| {
            let folder = folder.to_owned();
            |source| ProjectError::Folder { folder, source }
        };
        let folder = fs::canonicalize(folder).map_err(of_folder(folder))?;
        let dir = GitDir::of(&folder).ok_or_else(no_clone)?;
        let repo = dir.repository(places(), home).ok_or_else(no_clone)?;
        let clone = dir.checkout();
        let newest = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
        let newest = git.run(&Command::git(newest, GIT).cwd(clone))?;
        let commit: Sha = String::from_utf8_lossy(&newest.stdout)
            .trim()
            .parse()
            .map_err(|_| ProjectError::NoCommit(clone.to_owned()))?;
        let files = Files {
            clone,
            commit: &commit,
            runner: git,
        };
        let mut languages = Vec::new();
        for language in files.languages()? {
            let lacks = match language {
                Language::Rust => {
                    let version = Compiler::SERVES.version();
                    let toolchains = KeptPrograms::toolchains_of(programs);
                    let lacking = Pinned::of(version).lacking(&toolchains);
                    let lacking = lacking.map_err(of_folder(&toolchains))?;
                    let lacking = lacking.map(|_| {
                        format!(
                            "Rust {version}, which reads each project, is not installed; `rustup toolchain install {version} \
                             --profile minimal` installs it"
                        )
                    });
                    lacking.into_iter().collect()
                }
                Language::Scripts => {
                    let place = ScriptPrograms::place(programs.path());
                    ScriptPrograms::lacks(&place)?.into_iter().collect()
                }
                Language::Solidity => {
                    files.contracts_lack(programs.path())?.into_iter().collect()
                }
            };
            languages.push(Read { language, lacks });
        }
        match languages.is_empty() {
            true => Err(ProjectError::NoCode(clone.to_owned())),
            false => Ok(Project { repo, languages }),
        }
    }

    /// What the settings in `build` give the repository.
    pub(crate) fn set_up(self, build: &Build) -> Result<SetUp, ProjectError> {
        let reached = !AppConfig::named(build)
            || AppConfig::load(build)?
                .installations
                .keys()
                .any(|account| self.repo.is_of(account));
        let questions = Questions::of(build)?;
        Ok(SetUp {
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
        let mut languages = self.project.languages.iter();
        self.reached
            && self.asks
            && self.asks_ways
            && languages.all(|read| read.lacks.is_empty())
    }
}

impl fmt::Display for SetUp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Project { repo, languages } = &self.project;
        writeln!(f, "{repo}")?;
        writeln!(
            f,
            "- lints and call paths: the daemon reads the main branch and each pull request, and `co pr link` tells what it \
             finds, in"
        )?;
        for Read { language, lacks } in languages {
            if lacks.is_empty() {
                writeln!(f, "  - {language}: nothing to set up")?;
            }
            for lack in lacks {
                writeln!(f, "  - {language}, missing: {lack}")?;
            }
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
