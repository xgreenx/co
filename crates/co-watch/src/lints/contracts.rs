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
    Ancestry,
    Command,
    CommandRunner,
    Done,
    Env,
    Fork,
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

/// What tells that nobody outside the company wrote a part of a change.
#[derive(Clone, Copy, Debug)]
pub enum Whose {
    /// The addresses of the commits in a member's clone.
    ByClone,
    /// GitHub told so of each commit before; the folder is a copy of the daemon's, with no files beside it.
    ByGitHub,
}

/// A folder in which the tests of contracts can run.
pub struct Contracts<'c> {
    /// It.
    pub folder: &'c Path,
    /// What tells whose its changes are.
    pub whose: Whose,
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
        let clone = match self.whose {
            Whose::ByClone => {
                let top = self.git(&["rev-parse", "--show-toplevel"]);
                PathBuf::from(top.map_err(|_| NoClone)?.trim_end())
            }
            Whose::ByGitHub => self.folder.to_owned(),
        };
        let given = match self.start(change) {
            Ok(Some(start)) => self.read(&clone, &start, change),
            Ok(None) => return Err(NoClone),
            Err(why) => Err(why),
        };
        Ok(given.unwrap_or_else(|why| Some(Given::unread(&clone, why))))
    }

    /// Where `change` left its base; none in a clone that lacks one of its commits.
    fn start(&self, change: &LintAsk) -> Result<Option<Sha>, RunError> {
        let (base, head) = (change.base.to_string(), change.head.to_string());
        Ok(match self.fork(&base, &head)? {
            Fork::At(start) => start.parse().ok(),
            Fork::Apart | Fork::NotHere => None,
        })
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
        if matches!(self.whose, Whose::ByGitHub) {
            return Ok(None);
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
        let is_ours = |mail: &str| {
            mail == own.trim()
                || Login::of_address(mail).is_some_and(|login| login.opened_by_us())
        };
        let missing = format!("{ORIGIN_HEAD}..{}", change.head);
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
        let done = self.ran(args)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

impl Ancestry for Contracts<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        let command = Command::git(args, GIT)
            .cwd(self.folder)
            .env(Env::current().real().for_repo());
        self.runner.run(&command)
    }
}
