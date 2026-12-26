//! What the lints say of a change's contracts, read in a clone that holds the libraries which the contracts import. The
//! daemon's copy of a repository does not.

use std::{
    fmt,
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
    Repo,
    RunError,
    Sha,
};
use co_github::github::login::Login;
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

/// The default branch of a clone's repository, as last fetched.
const MAIN: &str = "refs/remotes/origin/HEAD";
/// Whom git names as the committer of what GitHub merged.
const GITHUB: &str = "noreply@github.com";

/// What was read of a change's contracts.
#[derive(Debug)]
pub struct Given {
    /// It.
    pub read: InContracts,
    /// The top folder of the clone.
    pub clone: PathBuf,
}

impl Given {
    /// Nothing, for the reason `why`.
    fn unread(clone: &Path, why: impl fmt::Display) -> Given {
        let linted = Linted {
            unread: vec![format!("the contracts: {why}")],
            ..Linted::default()
        };
        Given {
            read: InContracts {
                linted,
                ..InContracts::default()
            },
            clone: clone.to_owned(),
        }
    }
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
        let given = self.read(&clone, &start, change, rules);
        Ok(given.unwrap_or_else(|why| Some(Given::unread(&clone, why))))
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
        change: &LintAsk,
        rules: &LintRules,
    ) -> Result<Option<Given>, RunError> {
        let head = &change.head;
        let (from, to) = (start.to_string(), head.to_string());
        let changed = self.git(&["diff", "--name-only", "--no-renames", &from, &to])?;
        if !changed.lines().any(Solidity::reads) {
            return Ok(None);
        }
        if let Some(why) = self.others(change)? {
            let why = format!("no compiler reads them here: {why}");
            return Ok(Some(Given::unread(clone, why)));
        }
        let contracts = Solidity {
            clone,
            home: self.home,
            runner: self.runner,
            rules,
        };
        let (before, after) = (self.texts(clone, start)?, self.texts(clone, head)?);
        Ok(Some(Given {
            read: contracts.read(&before, &after),
            clone: clone.to_owned(),
        }))
    }

    /// Why somebody outside the company may have written a part of `change`, or of what it goes into; none where the
    /// default branch of its repository holds each commit that is not ours. Ours carry the address of this clone, or the one
    /// that GitHub gave the owner or the App.
    fn others(&self, change: &LintAsk) -> Result<Option<&'static str>, RunError> {
        let origin = self.git(&["config", "remote.origin.url"]).ok();
        if origin.and_then(|url| Repo::of_remote(url.trim())).as_ref()
            != Some(&change.repo)
        {
            return Ok(Some("the clone's `origin` is not the request's repository"));
        }
        if self.git(&["rev-parse", "--verify", MAIN]).is_err() {
            return Ok(Some(
                "the clone does not know the default branch: `git remote set-head origin --auto`",
            ));
        }
        let own = self.git(&["config", "user.email"]).unwrap_or_default();
        let is_ours = |mail: &str| {
            mail == own.trim()
                || Login::of_address(mail).is_some_and(|login| login.opened_by_us())
        };
        let missing = format!("{MAIN}..{}", change.head);
        let commits = self.git(&["log", "--format=%ae %ce", &missing])?;
        let has_others = commits.lines().any(|line| {
            let (author, committer) = line.split_once(' ').unwrap_or((line, ""));
            !is_ours(author) || !(committer == GITHUB || is_ours(committer))
        });
        Ok(has_others.then_some(
            "it holds a commit of somebody outside the company that the default branch lacks, as last fetched",
        ))
    }

    /// The files of `commit` that tell something of its contracts.
    fn texts(&self, clone: &Path, commit: &Sha) -> Result<Texts, RunError> {
        let files = Files {
            clone,
            commit,
            runner: self.runner,
        };
        let paths = files.paths()?;
        files.texts(
            paths
                .iter()
                .map(String::as_str)
                .filter(|path| Solidity::reads(path)),
        )
    }

    fn git(&self, args: &[&str]) -> Result<String, RunError> {
        let command = Command::git(args, GIT)
            .cwd(self.folder)
            .env(Env::current().real().for_repo());
        let done = self.runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
