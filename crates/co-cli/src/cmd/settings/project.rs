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
    GitDir,
    IfThere as _,
    Repo,
    RunError,
    company::PROGRAM_REPOSITORY,
};
use co_review::sets::{
    Questions,
    QuestionsError,
};
use co_store::hooks::ReplaceAs as _;
use thiserror::Error;

/// The workflow that makes the index of who calls whom.
const WORKFLOW: &str = ".github/workflows/callers.yml";
/// How long git may take for an answer.
const GIT: Duration = Duration::from_secs(60);
/// Where a clone says which branch is its repository's main one.
const MAIN: &str = "refs/remotes/origin/HEAD";

/// A clone of a repository that holds Rust.
pub(crate) struct RustProject {
    clone: PathBuf,
    repo: Repo,
    /// The repository's main branch.
    main: String,
}

/// Why a folder can't be set up.
#[derive(Debug, Error)]
pub(crate) enum ProjectError {
    /// It is in no clone.
    #[error("{} is in no clone of a repository of GitHub", .0.display())]
    NoClone(PathBuf),
    /// git knows no `Cargo.toml` in it.
    #[error("git knows no Cargo.toml in {}, so there is no Rust to set up", .0.display())]
    NoRust(PathBuf),
    /// The clone does not say which branch is the main one.
    #[error(
        "the clone does not say which branch is the main one: run `git remote set-head origin --auto` in it"
    )]
    NoMain,
    /// git gave no answer.
    #[error(transparent)]
    Git(#[from] RunError),
    /// The workflow was not read or written.
    #[error("{WORKFLOW}: {0}")]
    Workflow(#[from] io::Error),
    /// The App's settings do not read.
    #[error(transparent)]
    App(#[from] AppError),
    /// The questions' settings do not read.
    #[error(transparent)]
    Questions(#[from] QuestionsError),
}

/// How the workflow stands in the clone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workflow {
    /// It was written now.
    Laid,
    /// It stood as co lays it.
    Stood,
    /// Another text stands there, and stays.
    Other,
}

/// What a repository has once it is set up.
pub(crate) struct SetUp {
    project: RustProject,
    workflow: Workflow,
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
        folder: &Path,
        git: &impl CommandRunner,
    ) -> Result<RustProject, ProjectError> {
        let no_clone = || ProjectError::NoClone(folder.to_owned());
        let folder = fs::canonicalize(folder)?;
        let dir = GitDir::of(&folder).ok_or_else(no_clone)?;
        let repo = dir.origin().ok_or_else(no_clone)?;
        let clone = dir.checkout().to_owned();
        let crates =
            Command::git(["ls-files", "-z", "--", "Cargo.toml", "*/Cargo.toml"], GIT)
                .cwd(&clone);
        if git.run(&crates)?.checked()?.stdout.is_empty() {
            return Err(ProjectError::NoRust(clone));
        }
        let named =
            git.run(&Command::git(["symbolic-ref", "--quiet", MAIN], GIT).cwd(&clone))?;
        let main = String::from_utf8_lossy(&named.stdout)
            .trim()
            .strip_prefix("refs/remotes/origin/")
            .ok_or(ProjectError::NoMain)?
            .to_owned();
        Ok(RustProject { clone, repo, main })
    }

    /// Lays the workflow where none stands, and finds what the settings in `build` give the repository.
    pub(crate) fn set_up(self, build: &Build) -> Result<SetUp, ProjectError> {
        let reached = !AppConfig::named(build)
            || AppConfig::load(build)?
                .installations
                .keys()
                .any(|account| account.eq_ignore_ascii_case(self.repo.owner()));
        let questions = Questions::of(build)?;
        Ok(SetUp {
            workflow: self.lay()?,
            reached,
            asks: questions.is_some(),
            asks_ways: questions.is_some_and(|questions| questions.asks_ways()),
            project: self,
        })
    }

    /// The workflow's text for this repository.
    fn workflow(&self) -> String {
        include_str!("callers.yml")
            .replace("<main>", &format!("{:?}", self.main))
            .replace("<program>", &PROGRAM_REPOSITORY.to_string())
    }

    fn lay(&self) -> io::Result<Workflow> {
        let path = self.clone.join(WORKFLOW);
        let text = self.workflow();
        if let Some(stands) = fs::read(&path).if_there()? {
            return Ok(match stands == text.as_bytes() {
                true => Workflow::Stood,
                false => Workflow::Other,
            });
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        path.replace_as(text.as_bytes(), 0o644)?;
        Ok(Workflow::Laid)
    }
}

impl SetUp {
    /// Whether nothing is missing.
    pub(crate) fn whole(&self) -> bool {
        self.workflow != Workflow::Other && self.reached && self.asks && self.asks_ways
    }
}

impl fmt::Display for SetUp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let RustProject { repo, main, .. } = &self.project;
        writeln!(f, "{repo}")?;
        writeln!(
            f,
            "- checks: `co pr link` names each new free function that takes an object first; nothing to set up"
        )?;
        match self.workflow {
            Workflow::Laid => writeln!(
                f,
                "- traces: {WORKFLOW} is laid; once it is on `{main}`, each pull request that is ready has its traces"
            )?,
            Workflow::Stood => writeln!(f, "- traces: {WORKFLOW} stands")?,
            Workflow::Other => writeln!(
                f,
                "- traces, missing: {WORKFLOW} has another text, which stays; move it away and run this again for co's"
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
