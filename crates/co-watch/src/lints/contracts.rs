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
    ORIGIN_HEAD,
    Repo,
    RunError,
    Sha,
};
use co_github::github::login::Login;
use co_lints::{
    Lint,
    LintMode,
    LintRules,
};
use thiserror::Error;

use super::LintAsk;

/// How long git may take.
const GIT: Duration = Duration::from_secs(60);

/// How the name of a file of contracts ends.
const CONTRACT: &str = ".sol";
/// What is said while a side of the change waits for its index.
const ON_ITS_WAY: &str = "no test ran without them yet: the change waits for its build, which takes a minute or two; run `co pr link` again after it";
/// What is said where a side was read without an index.
const UNREAD: &str =
    "the compiler did not read the contracts on both sides of the change";
/// Whom git names as the committer of what GitHub merged.
const GITHUB: &str = "noreply@github.com";

/// What a change adds to its contracts.
#[derive(Debug)]
pub struct Given {
    /// Why nothing tells of its guards; none where something does.
    pub unread: Option<String>,
    /// The contracts that it changes.
    pub changed: Vec<String>,
    /// The projects to which it adds a guard, each ready to have it switched off.
    pub switched: Vec<Switched>,
    /// The top folder of the clone.
    pub clone: PathBuf,
    /// Whether a later look may tell more: a side of the change may still get its index, or a read failed.
    pub waits: bool,
}

impl Given {
    /// Nothing, for the reason `why`.
    fn unread(clone: &Path, changed: Vec<String>, why: impl fmt::Display) -> Given {
        Given {
            unread: Some(why.to_string()),
            changed,
            switched: Vec::new(),
            clone: clone.to_owned(),
            waits: false,
        }
    }

    /// Nothing for the failure `why`: for good where the commits hold too much, else until it passes.
    fn failed(clone: &Path, changed: Vec<String>, why: ShelfError) -> Given {
        match why {
            ShelfError::Git(RunError::TooMuch { .. }) => {
                Given::unread(clone, changed, why)
            }
            why => Given::waiting(clone, changed, why),
        }
    }

    /// Nothing yet, for the reason `why`, which may pass.
    fn waiting(clone: &Path, changed: Vec<String>, why: impl fmt::Display) -> Given {
        Given {
            waits: true,
            ..Given::unread(clone, changed, why)
        }
    }
}

/// The folder is in no clone that holds the change.
#[derive(Debug, Error)]
#[error(
    "this folder is in no clone that holds the change's commits: ask from one that does"
)]
pub struct NoClone;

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
        Ok(given
            .unwrap_or_else(|why| Some(Given::failed(&clone, Vec::new(), why.into()))))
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
        let changed =
            self.git(&["diff", "--name-only", "-z", "--no-renames", &from, &to])?;
        let changed = changed.split('\0').filter(|path| path.ends_with(CONTRACT));
        let changed: Vec<String> = changed.map(str::to_owned).collect();
        if changed.is_empty() {
            return Ok(None);
        }
        if let Some(why) = self.others(change)? {
            let why = format!("no test runs without them: {why}");
            return Ok(Some(Given::unread(clone, changed, why)));
        }
        let asked = Asked {
            clone,
            base: start.clone(),
            head: change.head.clone(),
        };
        Ok(Some(match self.shelf.switched(&asked, self.runner) {
            Ok(Some(switched)) => Given {
                unread: None,
                changed,
                switched,
                clone: clone.to_owned(),
                waits: false,
            },
            Ok(None) => match self.missing(&asked) {
                Ok((true, why)) => Given::waiting(clone, changed, why),
                Ok((false, why)) => Given::unread(clone, changed, why),
                Err(why) => Given::failed(clone, changed, why),
            },
            Err(why) => Given::failed(clone, changed, why),
        }))
    }

    /// Whether an index that a side of `asked` lacks may still come, and what is said of it.
    fn missing(&self, asked: &Asked<'_>) -> Result<(bool, &'static str), ShelfError> {
        let head = self.shelf.waits(&asked.head, Some(&asked.base))?;
        let base = self.shelf.waits(&asked.base, None)?;
        // Of a side that nobody read yet, no reason is kept.
        let is_on_its_way = (head && self.shelf.why(&asked.head)?.is_none())
            || (base && self.shelf.why(&asked.base)?.is_none());
        let why = match is_on_its_way {
            true => ON_ITS_WAY,
            false => UNREAD,
        };
        Ok((head || base, why))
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
