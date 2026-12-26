//! What two commits differ by, told from the daemon's own copies of the repositories. GitHub's compare lists at most 300 files, leaves out long patches and takes from an hourly limit.

use std::collections::HashMap;
use std::fmt::Debug;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use co_core::{Repo, Sha, Whole as _};

use super::Entered as _;
use crate::github::error::GitHubError;
use crate::github::mirror::{Mirror, Mirrors};
use crate::github::pull_request::Compare;
use crate::github::{GitHub, Result};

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
