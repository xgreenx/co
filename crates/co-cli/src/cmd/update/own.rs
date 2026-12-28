//! A version of which GitHub has no program: when this machine builds one, and its build in the company's queue.

use std::{
    fs,
    io::Write,
    path::PathBuf,
};

use co_callers::{
    Compiler,
    MakeError,
};
use co_core::{
    Env,
    IfThere as _,
    Refusal,
    Repo,
    RunError,
    Sha,
    System,
};
use co_github::Commit;
use co_run::What;
use co_watch::train::End;

use super::{
    fetch::Version,
    here::{
        Built,
        Here,
    },
    next::Out,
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
/// The words by which the queue names a build.
const WORDS: [&str; 4] = ["co", "version", "next", "--by-itself"];
/// The file in which a commit names its compiler.
const COMPILER: &str = "rust-toolchain.toml";

/// A version that this machine builds.
pub struct Wanted {
    /// Its commit.
    pub commit: Commit,
    /// The repository that holds the commit.
    pub history: PathBuf,
    /// The folder below which it is built.
    pub folder: PathBuf,
}

/// Builds the program of a version on this machine.
pub trait Builds {
    /// The program of `wanted`. Once the build's turn has come, `newer` gives the version that takes its place, if one did
    /// since, and `wanted` is that one then.
    fn build(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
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

impl InQueue<'_, '_, '_> {
    /// Refused where this program's compiler is another than the one that `wanted` names.
    fn compiles(&self, wanted: &Wanted) -> Result<(), Unbuilt> {
        let named = format!("{}:{COMPILER}", wanted.commit.rev);
        let named = GitIn::of(&wanted.history, self.env).git(&["show", &named])?;
        Ok(Compiler::SERVES.builds(&named)?)
    }
}

impl Builds for InQueue<'_, '_, '_> {
    fn build(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Refusal>,
    ) -> Result<Built, Unbuilt> {
        let toolchains = self.toolchains.as_ref().ok_or_else(|| {
            Refusal::new("this program names no compiler of its own for this system")
        })?;
        // Before the turn: a commit that waits for GitHub's program is met again at each call.
        self.compiles(wanted)?;
        let what = What::by_itself(
            (&wanted.commit.repo, &wanted.history, &wanted.commit.rev),
            WORDS.map(str::to_owned).into(),
        );
        self.queue.in_turn(what, || {
            if let Some(newer) = newer(&wanted.commit)? {
                *wanted = newer;
                self.compiles(wanted)?;
            }
            self.queue.room()?;
            let runner = System::default();
            let compiler = toolchains.laid(&runner).map_err(Refusal::of)?;
            let here = Here {
                history: &wanted.history,
                folder: &wanted.folder,
                toolchain: compiler.root(),
                carried: Carried::OURS,
                serves: Some(env!("CO_COMMIT")).filter(|commit| !commit.is_empty()),
                runner: &runner,
            };
            here.build(&wanted.commit.rev)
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

impl Way<'_> {
    /// The newest of `later`, the commits of `repo`'s main after a version, newest first, that this machine builds: its
    /// checks passed. None where the settings have it build none.
    pub(crate) fn own(
        &self,
        repo: &Repo,
        later: Vec<Sha>,
    ) -> Result<Option<Sha>, Refusal> {
        if later.is_empty() || !self.daemon()?.is_some_and(|next| next.here) {
            return Ok(None);
        }
        let passed = Commit::passed_on_main(repo, self.update.github);
        let passed = passed.map_err(Refusal::of)?;
        Ok(later.into_iter().find(|rev| passed.contains(rev)))
    }

    fn wanted(&self, commit: Commit) -> Result<Wanted, Refusal> {
        commit.prove(self.update.github).map_err(Refusal::of)?;
        Ok(Wanted {
            history: self.history(&commit)?,
            folder: self.proofs().own(&commit).join(FOLDER),
            commit,
        })
    }

    /// The newest version after `than` that this machine builds.
    fn passed_since(&self, than: &Commit) -> Result<Option<Wanted>, Refusal> {
        let Some(tip) = self.main().tip(&than.url(), "main")? else {
            return Ok(None);
        };
        let github = self.update.github;
        let later = github.merged(&than.repo, &tip, Some(&than.rev));
        let later = later.map_err(Refusal::of)?;
        let later = later.into_iter().map(|landed| landed.commit).collect();
        let newest = self.own(&than.repo, later)?.map(|rev| Commit {
            repo: than.repo.clone(),
            rev,
        });
        newest.map(|commit| self.wanted(commit)).transpose()
    }

    /// Builds the program of `next` and keeps it, or that of a newer one, which `next` is then. How the call ends where it
    /// does not go on with `next`: GitHub's program is waited for after all, or the newer one is looked at from the start.
    pub(crate) fn builds_own(
        &self,
        next: &mut Out,
        out: &mut dyn Write,
    ) -> Result<Option<End>, Halt> {
        let mut wanted = self.wanted(next.commit.clone()).at(Stage::Checks)?;
        out.print(format_args!(
            "GitHub has no program of {}: this machine builds it\n",
            next.version
        ))?;
        let newer = |than: &Commit| self.passed_since(than);
        let built = self.builds.build(&mut wanted, &newer);
        let Wanted { commit, folder, .. } = wanted;
        if let Err(error) = fs::remove_dir_all(&folder).if_there() {
            tracing::warn!(folder = %folder.display(), %error, "co version: the files of a build stay");
        }
        let is_newer = commit != next.commit;
        if is_newer {
            next.version = Version::of_main(&commit.rev);
            next.commit = commit;
            out.print(format_args!(
                "{} took its place in the queue\n",
                next.version
            ))?;
        }
        match built {
            Ok(built) => {
                let proofs = self.proofs();
                let kept = proofs.versions().keep_built(&next.commit.rev, built);
                kept.at(Stage::Fetch)?;
                Ok(is_newer.then_some(End::Answered))
            }
            Err(Unbuilt::Elsewhere(why)) => {
                out.print(format_args!("{why}\n"))?;
                Ok(Some(End::Newest))
            }
            // The run's output in the queue holds all of it.
            Err(Unbuilt::Later(why)) => Err(Tail(&why.to_string())).at(Stage::Fetch),
            Err(Unbuilt::Faulty(why)) => Err(Tail(&why.to_string())).at(Stage::Build),
        }
    }
}
