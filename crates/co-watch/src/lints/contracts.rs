//! What the lints say of a change's contracts, read in a clone that holds the libraries which the contracts import. The
//! daemon's copy of a repository does not.

use std::{
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::Files;
use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
    Sha,
};
use co_lints::{
    InContracts,
    LintRules,
    Linted,
    Solidity,
    Switched,
    Texts,
};
use thiserror::Error;

use super::LintAsk;

/// How long git may take.
const GIT: Duration = Duration::from_secs(60);

/// What was read of a change's contracts.
#[derive(Debug)]
pub struct Given {
    /// It.
    pub read: InContracts,
    /// The top folder of the clone.
    pub clone: PathBuf,
}

/// The folder is in no clone that holds the change.
#[derive(Debug, Error)]
#[error(
    "this folder is in no clone that holds the change's commits: ask from one that does"
)]
pub struct NoClone;

impl NoClone {
    /// What did not read of a change of `files`; nothing where none of them tells something of its contracts.
    pub fn linted(self, files: &[String]) -> Linted {
        let touched = files.iter().any(|path| Solidity::reads(path));
        Linted {
            unread: touched
                .then(|| format!("the contracts: {self}"))
                .into_iter()
                .collect(),
            ..Linted::default()
        }
    }
}

/// A folder in which contracts are read.
pub struct Contracts<'c> {
    /// It.
    pub folder: &'c Path,
    /// The home folder, below which forge keeps the compilers.
    pub home: &'c Path,
    /// What starts git, forge and solc.
    pub runner: &'c dyn CommandRunner,
}

impl Contracts<'_> {
    /// What the contracts of `change` give; none where `rules` ask nothing about contracts or the change touches none.
    pub fn given(
        &self,
        change: &LintAsk,
        rules: &LintRules,
    ) -> Result<Option<Given>, NoClone> {
        if !Solidity::asked(rules) && !Switched::asked(rules) {
            return Ok(None);
        }
        let top = self
            .git(&["rev-parse", "--show-toplevel"])
            .map_err(|_| NoClone)?;
        let clone = PathBuf::from(top.trim_end());
        let start = self.start(change).ok_or(NoClone)?;
        Ok(match self.read(&clone, &start, &change.head) {
            Ok(given) => given,
            Err(why) => Some(Given {
                read: InContracts {
                    linted: Linted {
                        unread: vec![format!("the contracts: {why}")],
                        ..Linted::default()
                    },
                    ..InContracts::default()
                },
                clone,
            }),
        })
    }

    /// Where `change` left its base; none in a clone that lacks one of its commits.
    fn start(&self, change: &LintAsk) -> Option<Sha> {
        let (base, head) = (change.base.to_string(), change.head.to_string());
        let start = self.git(&["merge-base", &base, &head]).ok()?;
        start.trim().parse().ok()
    }

    fn read(
        &self,
        clone: &Path,
        start: &Sha,
        head: &Sha,
    ) -> Result<Option<Given>, RunError> {
        let (from, to) = (start.to_string(), head.to_string());
        let changed = self.git(&["diff", "--name-only", "--no-renames", &from, &to])?;
        if !changed.lines().any(Solidity::reads) {
            return Ok(None);
        }
        let contracts = Solidity {
            clone,
            home: self.home,
            runner: self.runner,
        };
        let (before, after) = (self.texts(clone, start)?, self.texts(clone, head)?);
        Ok(Some(Given {
            read: contracts.read(&before, &after),
            clone: clone.to_owned(),
        }))
    }

    /// The files of `commit` that tell something of its contracts.
    fn texts(&self, clone: &Path, commit: &Sha) -> Result<Texts, RunError> {
        let files = Files {
            clone,
            commit,
            runner: self.runner,
        };
        let paths = files.paths()?;
        files.texts(paths.lines().filter(|path| Solidity::reads(path)))
    }

    fn git(&self, args: &[&str]) -> Result<String, RunError> {
        let command = Command::git(args, GIT)
            .cwd(self.folder)
            .env(Env::current().real().for_repo());
        let done = self.runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
