//! The program of a version built on this machine: in fences of the system, by a compiler of the daemon's own. Nothing that
//! the build wrote is used but the bytes answered here.

use std::{
    path::Path,
    process,
    time::Duration,
};

use co_callers::{
    Bounds,
    Compiler,
    MakeError,
    Making,
    Outside,
    Results,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    Refusal,
    Sha,
};
use co_sys::Bytes;

use super::fetch::Sum;
use crate::cmd::daemon::compiler::Carried;

/// How long git may take to compare two commits.
const GIT: Duration = Duration::from_secs(60);
/// What the clippy that a program carries is built from.
const CLIPPY: [&str; 2] = ["clippy", "crates/co-facts"];
/// The most memory that a build takes: with ten processors it holds 7 GB, and more with more of them.
const MEMORY: Bytes = Bytes(24 * Bytes::GB);
/// The most that a build's folder holds. A build from nothing leaves about 5 GB, estimated from the newest copy of each part,
/// and each version after it adds about half a GB, so some thirty versions begin with what was compiled before.
const FOLDER: Bytes = Bytes(30 * Bytes::GB);
/// The most that the folder of the tests holds. A build begins without what was compiled before where that takes two thirds of
/// it, 8 GB.
const TESTS: Bytes = Bytes(12 * Bytes::GB);

/// How long the tests for macOS alone may take, all programs together: beside other builds they take some 8 minutes.
const TESTS_TIME: Duration = Duration::from_secs(15 * 60);

/// What builds a version here.
#[derive(Clone, Copy)]
pub struct Here<'h> {
    /// The clone that holds the commits of main.
    pub history: &'h Path,
    /// The version's folder. Both builds go on below it, each in a folder of its own, and write nowhere else.
    pub folder: &'h Path,
    /// The compiler that the version names.
    pub compiler: Compiler,
    /// The compiler's folder, by its path without links.
    pub toolchain: &'h Path,
    /// The clippy that the program that runs carries.
    pub carried: Carried,
    /// The commit that the program that runs was built from, by its short name.
    pub serves: Option<&'h str>,
    /// What starts programs.
    pub runner: &'h dyn CommandRunner,
}

/// A program that was built here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// Its bytes, read once.
    pub program: Vec<u8>,
    /// Their SHA-256.
    pub sum: Sum,
    /// What compiled it.
    pub compiler: Compiler,
}

impl Here<'_> {
    /// Builds the program of `commit`, which carries the clippy that serves where the commit changes nothing of it.
    pub fn build(&self, commit: &Sha) -> Result<Built, MakeError> {
        let packed = self.clippy(commit)?;
        let program = self
            .making(commit, &self.folder.join("program"))
            .program(&packed)?;
        Ok(Built {
            sum: Sum::of(&program),
            program,
            compiler: self.compiler,
        })
    }

    /// Runs the tests of `commit` that macOS alone runs: their programs are built in one and started outside of it, with the
    /// clippy that the commit's program would carry. `scripts` is the folder of `node` and TypeScript.
    pub fn tests(&self, commit: &Sha, scripts: &Path) -> Result<Results, Refusal> {
        let packed = self.clippy(commit)?;
        let folder = self.folder.join("tests");
        let mut making = self.making(commit, &folder);
        making.bounds.folder = TESTS;
        let laid = making.lay(making.suites(&packed)?)?;
        let results = laid.run(Outside {
            compiler: &self.toolchain.join("bin"),
            scripts,
            starts: &|program| process::Command::new(program),
            time: TESTS_TIME,
        });
        Ok(results?)
    }

    /// The clippy that a program of `commit` carries, packed: the one that serves where the commit changes nothing of it.
    fn clippy(&self, commit: &Sha) -> Result<Vec<u8>, MakeError> {
        match self.keeps_clippy(commit)? {
            true => Ok(self.carried.packed.to_vec()),
            false => self.making(commit, &self.folder.join("clippy")).clippy(),
        }
    }

    fn making<'m>(&'m self, commit: &'m Sha, folder: &'m Path) -> Making<'m> {
        Making {
            clone: self.history,
            commit,
            folder,
            compiler: self.compiler,
            toolchain: self.toolchain,
            bounds: Bounds {
                memory: MEMORY,
                folder: FOLDER,
                ..Bounds::default()
            },
            runner: self.runner,
        }
    }

    /// Whether the clippy that serves is built from what `commit` holds, by the compiler that it links. A commit that git does not know differs.
    fn keeps_clippy(&self, commit: &Sha) -> Result<bool, MakeError> {
        let carries =
            self.compiler == Compiler::SERVES && !self.carried.packed.is_empty();
        let Some(serves) = self.serves.filter(|_| carries) else {
            return Ok(false);
        };
        let words = [
            "diff",
            "--quiet",
            "--no-ext-diff",
            serves,
            commit.as_str(),
            "--",
        ];
        let compared = Command::git(words.into_iter().chain(CLIPPY), GIT)
            .cwd(self.history)
            .env(Env::current().real().for_repo().own_git());
        Ok(self.runner.run(&compared)?.succeeded())
    }
}
