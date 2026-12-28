//! A version of which GitHub has no program: when this machine builds one, and its build in the company's queue.

use std::{
    fs,
    io::Write,
    path::Path,
};

use co_callers::{
    Compiler,
    MakeError,
};
use co_core::{
    Clock as _,
    Env,
    IfThere as _,
    Refusal,
    Repo,
    RunError,
    Sha,
    System,
    SystemClock,
};
use co_github::Commit;
use co_run::What;
use jiff::Timestamp;

use super::{
    fetch::WORKFLOW,
    here::{
        Built,
        Here,
    },
    version::{
        At as _,
        Halt,
        Stage,
        Tail,
        Way,
    },
};
use crate::{
    cmd::{
        daemon::compiler::Carried,
        msg::Print as _,
        run::Queue,
        toolchain::OwnToolchains,
    },
    git_in::GitIn,
};

/// The folder of the builds in that of the version.
const FOLDER: &str = "build";
/// How the name of each job of the release begins that builds the program.
const BUILD: &str = "Build";
/// The words by which the queue names a build.
const WORDS: [&str; 4] = ["co", "version", "next", "--by-itself"];
/// The file in which a commit names its compiler.
const COMPILER: &str = "rust-toolchain.toml";

/// Builds the program of a version on this machine.
pub trait Builds {
    /// The program of `version`, whose commit the repository `history` holds, built below `folder`.
    fn build(
        &self,
        version: &Commit,
        history: &Path,
        folder: &Path,
    ) -> Result<Built, Unbuilt>;
}

/// Why no program came of a version.
#[derive(Debug, thiserror::Error)]
pub enum Unbuilt {
    /// Another compiler builds it than the one that this program brings: GitHub's program of it is waited for.
    #[error("this machine does not build it: {0}")]
    Elsewhere(MakeError),
    /// Nothing says that its code is at fault: a later call builds it.
    #[error("{0}")]
    Later(Refusal),
    /// It does not compile, or its program is not what it has to be.
    #[error("{0}")]
    Faulty(MakeError),
}

impl From<MakeError> for Unbuilt {
    fn from(error: MakeError) -> Unbuilt {
        match error {
            MakeError::OtherCompiler { .. } => Unbuilt::Elsewhere(error),
            MakeError::NoCompiler(_)
            | MakeError::NoProgram(_)
            | MakeError::Refused(_)
            | MakeError::Run(RunError::Failed { .. }) => Unbuilt::Faulty(error),
            MakeError::Run(_)
            | MakeError::Unfetched(_)
            | MakeError::Fenced(_)
            | MakeError::Checkout(_)
            | MakeError::Folder(_)
            | MakeError::Io { .. } => Unbuilt::Later(error.into()),
        }
    }
}

impl From<Refusal> for Unbuilt {
    fn from(why: Refusal) -> Unbuilt {
        Unbuilt::Later(why)
    }
}

/// What builds a version in its turn in the company's queue, by a compiler of the update's own.
pub(crate) struct InQueue<'q, 'c, 'e> {
    pub(crate) queue: &'q Queue<'c, 'e>,
    pub(crate) toolchains: Option<OwnToolchains>,
    pub(crate) env: &'q Env,
}

impl Builds for InQueue<'_, '_, '_> {
    fn build(
        &self,
        version: &Commit,
        history: &Path,
        folder: &Path,
    ) -> Result<Built, Unbuilt> {
        let toolchains = self.toolchains.as_ref().ok_or_else(|| {
            Refusal::new("this program names no compiler of its own for this system")
        })?;
        let named = format!("{}:{COMPILER}", version.rev);
        let named = GitIn::of(history, self.env).git(&["show", &named])?;
        // Before the turn: a commit that waits for GitHub's program is met again at each call.
        Compiler::SERVES.builds(&named)?;
        let what = What::by_itself(
            (&version.repo, history, &version.rev),
            WORDS.map(str::to_owned).into(),
        );
        self.queue.in_turn(what, || {
            self.queue.room()?;
            let runner = System::default();
            let compiler = toolchains.laid(&runner).map_err(Refusal::of)?;
            let here = Here {
                history,
                folder,
                toolchain: compiler.root(),
                carried: Carried::OURS,
                serves: Some(env!("CO_COMMIT")).filter(|commit| !commit.is_empty()),
                runner: &runner,
            };
            here.build(&version.rev)
                .map_err(|error| match error.into() {
                    // A compiler that finds no room fails as one that finds a fault does.
                    Unbuilt::Faulty(error) => match self.queue.room() {
                        Ok(()) => Unbuilt::Faulty(error),
                        Err(full) => Unbuilt::Later(full),
                    },
                    other => other,
                })
        })
    }
}

/// What this machine does about the commits of which no version is out.
pub(crate) enum Own {
    /// It builds this one.
    Now(Sha),
    /// It may build one from then on.
    From(Timestamp),
    /// It waits for GitHub.
    Never,
}

impl Way<'_> {
    /// What this machine does about `later`, the commits of `repo`'s main after the last version, newest first: once the
    /// first of them whose checks passed has waited as long as the settings say, it builds the newest that passed them.
    /// A release that has a machine for its build goes on.
    pub(crate) fn own(&self, repo: &Repo, later: Vec<Sha>) -> Result<Own, Refusal> {
        let wait = self.daemon()?.and_then(|next| next.here_after);
        let Some(wait) = wait.filter(|_| !later.is_empty()) else {
            return Ok(Own::Never);
        };
        let github = self.update.github;
        let passed = Commit::passed_on_main(repo, github).map_err(Refusal::of)?;
        let mut passed = later
            .into_iter()
            .filter_map(|rev| Some((Timestamp::from(*passed.get(&rev)?), rev)))
            .peekable();
        let Some((_, newest)) = passed.peek().cloned() else {
            return Ok(Own::Never);
        };
        let from = passed.map(|(at, _)| at).min().unwrap_or_default();
        let from = from.checked_add(wait).map_err(Refusal::of)?;
        if SystemClock.now() < from {
            return Ok(Own::From(from));
        }
        let commit = Commit {
            repo: repo.clone(),
            rev: newest,
        };
        let jobs = commit.under_way(WORKFLOW, github).map_err(Refusal::of)?;
        let builds = jobs
            .iter()
            .any(|job| job.machine && job.name.starts_with(BUILD));
        Ok(match builds {
            true => Own::Never,
            false => Own::Now(commit.rev),
        })
    }

    /// Builds the program of `version` and keeps it. False where GitHub's is waited for after all.
    pub(crate) fn builds_own(
        &self,
        version: &Commit,
        out: &mut dyn Write,
    ) -> Result<bool, Halt> {
        version.prove(self.update.github).at(Stage::Checks)?;
        let history = self.history(version).at(Stage::Checks)?;
        let proofs = self.proofs();
        let folder = proofs.own(version).join(FOLDER);
        out.print(format_args!(
            "GitHub has no program of {version}: this machine builds it\n"
        ))?;
        let built = self.builds.build(version, &history, &folder);
        if let Err(error) = fs::remove_dir_all(&folder).if_there() {
            tracing::warn!(folder = %folder.display(), %error, "co version: the files of a build stay");
        }
        match built {
            Ok(built) => {
                let kept = proofs.versions().keep_built(&version.rev, built);
                kept.at(Stage::Fetch)?;
                Ok(true)
            }
            Err(Unbuilt::Elsewhere(why)) => {
                out.print(format_args!("{why}\n"))?;
                Ok(false)
            }
            // The run's output in the queue holds all of it.
            Err(Unbuilt::Later(why)) => Err(Tail(&why.to_string())).at(Stage::Fetch),
            Err(Unbuilt::Faulty(why)) => Err(Tail(&why.to_string())).at(Stage::Build),
        }
    }
}
