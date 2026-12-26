//! The line of finished work that the limit of ready requests keeps from its reviewers. Its author goes on with another
//! piece meanwhile, and hears once a place is free, whoever waited longest first.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, SyncSender};

use co_core::{At, PullRequestRef, Repo, Sha, Whole as _};
use co_github::OpenPull;
use co_messages::messages::record::Wake;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::duty::{News, Tell};
use crate::event::{GitHubEvent, PrChange};
use crate::hook::Kind;
use crate::prs::Hears;
use crate::state::{StateError, StateFile};

/// How long a free place is kept for whoever heard of it.
const KEPT: SignedDuration = SignedDuration::from_mins(15);

/// Where a branch stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tip {
    /// Its name.
    pub branch: String,
    /// Its last commit.
    pub head: Sha,
}

/// A finished change that waits for a place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// Its author, by the roster's id.
    pub member: String,
    /// The author's name.
    pub name: String,
    /// The repository it goes into.
    pub repo: Repo,
    /// Its draft, where it has one.
    pub own: Option<PullRequestRef>,
    /// Its branch as it was finished.
    pub tip: Tip,
    /// Since when it waits.
    pub since: At,
    /// When its author heard of a free place; none before.
    pub told: Option<At>,
}

impl Finished {
    fn is(&self, repo: &Repo, branch: &str) -> bool {
        self.repo == *repo && self.tip.branch == branch
    }

    /// Whether it still has to go in, by the `open` requests of its repository.
    fn is_left_out(&self, open: &[OpenPull]) -> bool {
        match &self.own {
            Some(own) => open.iter().any(|one| one.pr == *own && one.draft),
            None => open.iter().all(|one| one.branch != self.tip.branch),
        }
    }

    /// What its author hears once one of the `most` places of its repository is free.
    fn call(&self, most: usize) -> Tell {
        let (what, how) = match &self.own {
            Some(own) => (own.to_string(), format!("`gh pr ready {own}`")),
            None => (
                format!("your branch `{}`", self.tip.branch),
                "open its request, from the folder of the branch,".to_owned(),
            ),
        };
        let text = format!(
            "**One of the {most} places of {} is free for {what}:** {how} within {} minutes. After that the next in line \
             hears of it.",
            self.repo,
            KEPT.as_mins()
        );
        Tell::ask(self.member.clone(), text, Wake::Now)
    }
}

/// The line of each repository, kept in one file.
#[derive(Debug)]
pub struct PlaceLine {
    line: Mutex<StateFile<Vec<Finished>>>,
    bell: SyncSender<()>,
    rung: Mutex<Option<Receiver<()>>>,
}

impl PlaceLine {
    /// The file's name in the daemon's state.
    pub const FILE: &'static str = "place-line.json";

    /// The line kept at `path`; an empty one where that holds no line.
    pub fn open(path: PathBuf) -> Result<PlaceLine, StateError> {
        let line = match StateFile::open(path.clone()) {
            Err(error @ StateError::Shape { .. }) => {
                tracing::warn!(%error, "placeline: whoever waited for a place has to ask again");
                StateFile::fresh(path)
            }
            line => line?,
        };
        // One place: news that waits already covers the next.
        let (bell, rung) = mpsc::sync_channel(1);
        Ok(PlaceLine {
            line: Mutex::new(line),
            bell,
            rung: Mutex::new(Some(rung)),
        })
    }

    /// Changes the line; one that did not save stands until the daemon ends.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Finished>) -> T) -> T {
        let mut line = self.line.lock().whole();
        let mut now = line.state().clone();
        let done = change(&mut now);
        if let Err(error) = line.save(&now) {
            tracing::warn!(%error, "placeline: a change of the line is not kept");
        }
        done
    }

    /// Puts `finished` at the end of its line, or leaves it where it stands already, and says how many stand before it.
    pub fn join(&self, finished: Finished) -> usize {
        self.change(|line| {
            let at = line.iter().position(|one| one.is(&finished.repo, &finished.tip.branch));
            let before = line.iter().take(at.unwrap_or(line.len()));
            let before = before.filter(|one| one.repo == finished.repo).count();
            match at.and_then(|at| line.get_mut(at)) {
                Some(stands) => {
                    let since = stands.since;
                    *stands = Finished { since, ..finished };
                }
                None => line.push(finished),
            }
            before
        })
    }

    /// Takes the change on `branch` of `repo` out of the line.
    pub fn leave(&self, repo: &Repo, branch: &str) {
        self.change(|line| line.retain(|one| !one.is(repo, branch)));
    }

    /// Those that wait and whose author has not heard of a place.
    pub fn waiting(&self) -> Vec<Finished> {
        let line = self.line.lock().whole();
        line.state().iter().filter(|one| one.told.is_none()).cloned().collect()
    }

    /// The repositories that somebody waits in.
    pub(crate) fn repositories(&self) -> BTreeSet<Repo> {
        let line = self.line.lock().whole();
        line.state().iter().map(|one| one.repo.clone()).collect()
    }

    /// The drafts in line, those too whose author heard of a place.
    pub(crate) fn drafts(&self) -> BTreeSet<PullRequestRef> {
        let line = self.line.lock().whole();
        line.state().iter().filter_map(|one| one.own.clone()).collect()
    }

    /// Who hears at `now` that a place in `repo` is free, where `most` requests may be ready, `done` are and `open` are
    /// all it has: as many as places are free, less those that somebody heard of and has not taken yet.
    pub(crate) fn call(
        &self,
        repo: &Repo,
        (done, most): (usize, usize),
        open: &[OpenPull],
        now: Timestamp,
    ) -> Vec<Tell> {
        self.change(|line| {
            line.retain(|one| {
                let missed = one.told.is_some_and(|told| now.duration_since(told.into()) >= KEPT);
                one.repo != *repo || one.is_left_out(open) && !missed
            });
            let of_repo = line.iter_mut().filter(|one| one.repo == *repo);
            let (called, waiting): (Vec<_>, Vec<_>) = of_repo.partition(|one| one.told.is_some());
            let free = most.saturating_sub(done + called.len());
            let first = waiting.into_iter().take(free);
            first
                .map(|one| {
                    one.told = Some(now.into());
                    one.call(most)
                })
                .collect()
        })
    }

    /// What tells of a change that may free a place; none once it was taken.
    pub(crate) fn news(&self) -> Option<Box<dyn News>> {
        let rung = self.rung.lock().whole().take()?;
        Some(Box::new(rung))
    }
}

impl Hears for PlaceLine {
    /// A push to a branch makes it work again, and a request that merged, closed or went back to a draft frees a place.
    fn hear(&self, event: &GitHubEvent) {
        if let (Kind::Push, Some(branch), Some(head)) = (event.kind, &event.branch, &event.head) {
            let moved = |one: &Finished| one.is(&event.repo, branch) && one.tip.head != *head;
            if self.line.lock().whole().state().iter().any(moved) {
                self.leave(&event.repo, branch);
            }
        }
        let frees = matches!(event.change, Some(PrChange::State | PrChange::Aside));
        if frees && self.waiting().iter().any(|one| one.repo == event.repo) {
            // Full or closed: a look is due already, or nobody looks.
            let _ = self.bell.try_send(());
        }
    }
}
