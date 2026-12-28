//! The guards that a change adds to its contracts, for a clone in which the tests can run without them.

use std::{
    fmt,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::{
    Asked,
    ORIGIN_HEAD,
    Shelf,
    ShelfError,
    Switched,
};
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
    Lint,
    LintMode,
    LintRules,
    Linted,
};
use thiserror::Error;

use super::LintAsk;

/// How long git may take.
const GIT: Duration = Duration::from_secs(60);

/// How the name of a file of contracts ends.
const CONTRACT: &str = ".sol";
/// What is said while a side of the change waits for its index.
const ON_ITS_WAY: &str = "no test ran without them yet: the change waits for its build, which takes a minute or two; run `co pr link` again after it";
/// Whom git names as the committer of what GitHub merged.
const GITHUB: &str = "noreply@github.com";

/// What a change adds to its contracts.
#[derive(Debug)]
pub struct Given {
    /// Why nothing tells of its guards; empty where something does.
    pub linted: Linted,
    /// The projects to which it adds a guard, each ready to have it switched off.
    pub switched: Vec<Switched>,
    /// The top folder of the clone.
    pub clone: PathBuf,
    /// Whether a side of the change has no index yet, and may get one.
    pub waits: bool,
}

impl Given {
    /// Nothing, for the reason `why`.
    fn unread(clone: &Path, why: impl fmt::Display) -> Given {
        let linted = Linted {
            unread: vec![format!("the guards of the contracts: {why}")],
            ..Linted::default()
        };
        Given {
            linted,
            switched: Vec::new(),
            clone: clone.to_owned(),
            waits: false,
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
        let touched = files.iter().any(|path| path.ends_with(CONTRACT));
        Linted {
            unread: touched
                .then(|| format!("the guards of the contracts: {self}"))
                .into_iter()
                .collect(),
            ..Linted::default()
        }
    }
}

/// What holds each commit of somebody outside the company that the owner let in.
#[derive(Clone, Copy, Debug)]
pub enum Trunk<'c> {
    /// The default branch as the member's clone last fetched it. The clone's own address is ours.
    Fetched,
    /// This commit of it, in a copy of the daemon's, which has no files beside it and no address of its own.
    At(&'c Sha),
}

/// A folder in which the tests of contracts can run.
pub struct Contracts<'c> {
    /// It.
    pub folder: &'c Path,
    /// What its changes are held against.
    pub trunk: Trunk<'c>,
    /// The indexes of its repository.
    pub shelf: &'c Shelf,
    /// What starts git.
    pub runner: &'c dyn CommandRunner,
}

impl Contracts<'_> {
    /// The guards that `change` adds; none where `rules` ask nothing about them or it touches no contract.
    pub fn given(
        &self,
        change: &LintAsk,
        rules: &LintRules,
    ) -> Result<Option<Given>, NoClone> {
        if rules.mode(Lint::UNTESTED_GUARD.name) == LintMode::Off {
            return Ok(None);
        }
        let clone = match self.trunk {
            Trunk::Fetched => {
                let top = self.git(&["rev-parse", "--show-toplevel"]);
                PathBuf::from(top.map_err(|_| NoClone)?.trim_end())
            }
            Trunk::At(_) => self.folder.to_owned(),
        };
        let start = self.start(change).ok_or(NoClone)?;
        let given = self.read(&clone, &start, change);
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
    ) -> Result<Option<Given>, RunError> {
        let head = &change.head;
        let (from, to) = (start.to_string(), head.to_string());
        let changed = self.git(&["diff", "--name-only", "--no-renames", &from, &to])?;
        if !changed.lines().any(|path| path.ends_with(CONTRACT)) {
            return Ok(None);
        }
        if let Some(why) = self.others(change)? {
            let why = format!("no test runs without them: {why}");
            return Ok(Some(Given::unread(clone, why)));
        }
        let asked = Asked {
            clone,
            base: start.clone(),
            head: change.head.clone(),
        };
        // A side that nobody read yet, with no reason why it can't be.
        let waits = |commit: &Sha| {
            let is_kept = self.shelf.holds(commit)?;
            Ok::<bool, ShelfError>(!is_kept && self.shelf.why(commit)?.is_none())
        };
        Ok(Some(match self.shelf.switched(&asked, self.runner) {
            Ok(Some(switched)) => Given {
                linted: Linted::default(),
                switched,
                clone: clone.to_owned(),
                waits: false,
            },
            Ok(None) => {
                let is_on_its_way =
                    waits(&asked.head).and_then(|head| Ok(head || waits(&asked.base)?));
                match is_on_its_way {
                    Ok(true) => Given {
                        waits: true,
                        ..Given::unread(clone, ON_ITS_WAY)
                    },
                    Ok(false) => Given::unread(
                        clone,
                        "the compiler did not read the contracts on both sides of the change",
                    ),
                    Err(why) => Given::unread(clone, why),
                }
            }
            Err(why) => Given::unread(clone, why),
        }))
    }

    /// Why somebody outside the company may have written a part of `change`, or of what it goes into; none where the
    /// default branch of its repository holds each commit that is not ours. Ours carry the address of this clone, or the one
    /// that GitHub gave the owner or the App.
    fn others(&self, change: &LintAsk) -> Result<Option<&'static str>, RunError> {
        if let Trunk::At(trunk) = self.trunk {
            return self.beyond(trunk.as_str(), None, &change.head);
        }
        let origin = self.git(&["config", "remote.origin.url"]).ok();
        if origin.and_then(|url| Repo::of_remote(url.trim())).as_ref()
            != Some(&change.repo)
        {
            return Ok(Some("the clone's `origin` is not the request's repository"));
        }
        if self.git(&["rev-parse", "--verify", ORIGIN_HEAD]).is_err() {
            return Ok(Some(
                "the clone does not know the default branch: `git remote set-head origin --auto`",
            ));
        }
        let own = self.git(&["config", "user.email"]).unwrap_or_default();
        self.beyond(ORIGIN_HEAD, Some(own.trim()), &change.head)
    }

    /// The same of the commits that `head` holds and `trunk` lacks, where `own` is an address of ours too.
    fn beyond(
        &self,
        trunk: &str,
        own: Option<&str>,
        head: &Sha,
    ) -> Result<Option<&'static str>, RunError> {
        let is_ours = |mail: &str| {
            own == Some(mail)
                || Login::of_address(mail).is_some_and(|login| login.opened_by_us())
        };
        let missing = format!("{trunk}..{head}");
        let commits = self.git(&["log", "--format=%ae %ce", &missing])?;
        let has_others = commits.lines().any(|line| {
            let (author, committer) = line.split_once(' ').unwrap_or((line, ""));
            !is_ours(author) || !(committer == GITHUB || is_ours(committer))
        });
        Ok(has_others.then_some(
            "it holds a commit of somebody outside the company that the default branch lacks, as last fetched",
        ))
    }

    fn git(&self, args: &[&str]) -> Result<String, RunError> {
        let command = Command::git(args, GIT)
            .cwd(self.folder)
            .env(Env::current().real().for_repo());
        let done = self.runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
