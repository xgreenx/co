//! Who tells what two commits differ by: the daemon from its own copies of the repositories, and each command by asking
//! the daemon. GitHub's compare lists at most 300 files, leaves out long patches and takes from an hourly limit.

use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use co_core::daemon::{Daemon, Route, Socket, Unanswered, ask};
use co_core::{Repo, Sha, Whole as _};
use serde::{Deserialize, Serialize};

use super::Entered as _;
use crate::github::error::GitHubError;
use crate::github::mirror::{Mirror, Mirrors};
use crate::github::pull_request::Compare;
use crate::github::{GitHub, Result};

/// How long a command waits for the daemon, whose copy may first have to fetch: the first fetch of a large repository took
/// seven seconds. It may hold the store meanwhile.
const ANSWER: Duration = Duration::from_secs(20);

/// How long a fetch may take: whoever compares in that repository waits for it.
const FETCH: Duration = Duration::from_secs(60);

/// Who tells of two commits in place of the GitHub at hand.
pub trait TellsCompares: Debug + Send + Sync {
    /// The compare of the base and the head of `pair` in `repo`; asked of `github` where nobody else is there to tell it.
    fn compare(&self, github: &dyn GitHub, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Compare>;

    /// Whether the history of `newer` holds `older`: asked of `github` unless somebody else tells it.
    fn holds(&self, github: &dyn GitHub, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool> {
        github.contains(repo, older, newer.as_str())
    }
}

/// The copies of the repositories that commits are compared in. A copy that lacks one fetches it, once.
#[derive(Debug)]
pub struct Copies {
    /// Nobody else fetches into them.
    mirrors: Mirrors,
    /// One for each repository: a fetch may make its copy anew, so it waits for whoever reads it.
    turns: Mutex<HashMap<Repo, Arc<RwLock<()>>>>,
}

impl Copies {
    /// Those in `mirrors`, a folder of their own.
    pub fn of(mirrors: Mirrors) -> Copies {
        Copies {
            mirrors,
            turns: Mutex::default(),
        }
    }

    /// The compare of the base and the head of `pair` in `repo`.
    pub fn compared(&self, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Compare> {
        self.told(repo, [base, head], |copy| copy.compare(base, head))
    }

    /// What `tell` says of the commits `of` in the copy of `repo`, which fetches them once where `tell` finds one
    /// lacking.
    fn told<T>(&self, repo: &Repo, of: [&Sha; 2], tell: impl Fn(&Mirror<'_>) -> Result<Option<T>>) -> Result<T> {
        let turn = self.turns.enter().entry(repo.clone()).or_default().clone();
        let copy = self.mirrors.of(repo).within(FETCH);
        let reading = turn.read().whole();
        let held = tell(&copy)?;
        drop(reading);
        if let Some(told) = held {
            return Ok(told);
        }
        let fetching = turn.write().whole();
        // Whoever fetched before may have brought them.
        let brought = match tell(&copy)? {
            Some(told) => Some(told),
            None => {
                copy.hold(&of)?;
                tell(&copy)?
            }
        };
        drop(fetching);
        brought.ok_or_else(|| GitHubError::Shape {
            what: format!("the copy of {repo} for {} and {}", of[0], of[1]),
            answer: "it lacks one of them after a fetch of both".to_owned(),
        })
    }
}

impl TellsCompares for Copies {
    fn compare(&self, _: &dyn GitHub, repo: &Repo, pair: (&Sha, &Sha)) -> Result<Compare> {
        self.compared(repo, pair)
    }

    fn holds(&self, _: &dyn GitHub, repo: &Repo, newer: &Sha, older: &Sha) -> Result<bool> {
        self.told(repo, [newer, older], |copy| copy.holds(newer, older))
    }
}

/// `github.compare`: what two commits differ by, from the daemon's copies.
pub struct CompareRoute;

impl Route for CompareRoute {
    const NAME: &'static str = "github.compare";
    type Ask = Between;
    type Answer = ToldCompare;
    const WRITES: bool = false;
}

/// Two commits of a repository.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Between {
    /// The repository.
    pub repo: Repo,
    /// The base.
    pub base: Sha,
    /// The head.
    pub head: Sha,
}

/// What the copies tell of two commits.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToldCompare {
    /// What they differ by.
    Compared(Compare),
    /// They can't be compared, and asking again brings the same.
    Never(String),
    /// The fetch failed.
    NotNow(String),
}

impl ToldCompare {
    /// What `copies` tell of `between`.
    pub fn by(copies: &Copies, Between { repo, base, head }: &Between) -> ToldCompare {
        match copies.compared(repo, (base, head)) {
            Ok(compare) => ToldCompare::Compared(compare),
            Err(error) if error.answered() => ToldCompare::Never(error.to_string()),
            Err(error) => ToldCompare::NotNow(error.to_string()),
        }
    }
}

/// The daemon at a socket, asked for its copies' word until it owes one answer.
#[derive(Debug)]
pub struct AsksDaemon {
    socket: Socket,
    /// Whether it gave no answer once: a command asks for several compares, and waits for a daemon that hangs only once.
    silent: AtomicBool,
}

impl AsksDaemon {
    /// The one at `socket`.
    pub fn at(socket: Socket) -> AsksDaemon {
        AsksDaemon {
            socket,
            silent: AtomicBool::new(false),
        }
    }
}

impl TellsCompares for AsksDaemon {
    /// A daemon that is not there, or older than the question, tells nothing: then GitHub is asked.
    fn compare(&self, github: &dyn GitHub, repo: &Repo, (base, head): (&Sha, &Sha)) -> Result<Compare> {
        let by_github = || github.compare(repo, base.as_str(), head.as_str());
        if self.silent.load(Ordering::Relaxed) {
            return by_github();
        }
        let between = Between {
            repo: repo.clone(),
            base: base.clone(),
            head: head.clone(),
        };
        let daemon: &dyn Daemon = &self.socket;
        let told = ask::<CompareRoute>(daemon, &between, ANSWER).inspect_err(|error: &Unanswered| {
            tracing::debug!(%error, "the daemon compares nothing, so GitHub is asked");
        });
        match told {
            Ok(ToldCompare::Compared(compare)) => Ok(compare),
            Ok(ToldCompare::Never(answer)) => Err(GitHubError::Shape {
                what: format!("the daemon's copy of {repo}"),
                answer,
            }),
            Ok(ToldCompare::NotNow(stderr)) => Err(GitHubError::Failed {
                command: format!("the daemon's fetch of {repo}"),
                stderr,
            }),
            Err(_) => {
                self.silent.store(true, Ordering::Relaxed);
                by_github()
            }
        }
    }
}
