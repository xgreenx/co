//! The news waiting for the worker, and the file that holds it over a restart.

use crate::{
    event::OutsidePost,
    hook::delivery::Kind,
    state::StateFile,
};
use co_core::{
    PullRequestRef,
    Repo,
    Sha,
    Whole as _,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{
        Condvar,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};

/// The most news waiting for the worker; past it an event is refused, and GitHub lists the delivery as failed.
const WAITING: usize = 1024;

/// What an event may be news of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum News {
    /// The PR may have moved in any way: it merged, closed, opened again or was pushed to.
    Moved,
    /// The PR's branch was pushed to.
    Pushed,
    /// The PR is a draft no more.
    Ready,
    /// The PR stays open at the same head, and may ask a review.
    Aside,
    /// A review was submitted.
    Review,
    /// A comment was written on the PR's conversation.
    Comment,
    /// CI ended on the PR's head.
    Ci,
    /// The PR was pushed to a while ago: its head may run no check at all.
    Unchecked,
    /// A member's approve of the PR was recorded.
    Approve,
}

impl News {
    /// The news of a PR an event of `kind` may bring; none for a kind that is of no PR.
    pub(crate) fn of(kind: Kind) -> Option<News> {
        match kind {
            Kind::PullRequest => Some(News::Moved),
            Kind::PullRequestReview | Kind::PullRequestReviewComment => {
                Some(News::Review)
            }
            Kind::IssueComment => Some(News::Comment),
            Kind::CheckSuite | Kind::CheckRun => Some(News::Ci),
            Kind::WorkflowRun | Kind::Issues | Kind::Push => None,
        }
    }
}

/// What an event has the worker read again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Item {
    /// A PR, for this news of it.
    Pr(PullRequestRef, News),
    /// A comment or a review from outside the repository, which this news of a PR is of.
    Outside(PullRequestRef, News, OutsidePost),
    /// The runs at a commit of a repository that no one PR's head is, for a release's.
    Runs(Repo, Sha),
    /// The runs of a repository that an item on the owner's list waits on, or whose approval ended one.
    Awaited(Repo),
    /// The issues of a repository, for one somebody is to be told of.
    Issues(Repo),
    /// The checks on a repository's main branch.
    Main(Repo),
}

impl Item {
    /// Whether it waits for nothing `other` does not: the same news, or the same news of a PR by one from outside,
    /// whichever comment it is.
    pub(crate) fn same(&self, other: &Item) -> bool {
        match (self, other) {
            (Item::Outside(pr, news, outside), Item::Outside(other, others, held)) => {
                (pr, news, outside.by) == (other, others, held.by)
            }
            (item, other) => item == other,
        }
    }
}

/// Why an event was refused: the worker is that far behind.
#[derive(Debug, thiserror::Error)]
#[error("{WAITING} events' news wait already")]
pub struct Full;

/// The news waiting for the worker, each once, and the signal that some came.
pub(crate) struct Waiting {
    news: Mutex<Untaken>,
    came: Condvar,
}

/// The news no notice told yet, and the file that holds it over a restart.
struct Untaken {
    /// What the worker has not taken, oldest first.
    waiting: VecDeque<Item>,
    /// What the worker took and tells now.
    taken: Option<Item>,
    /// What the worker could not tell, oldest first.
    kept: VecDeque<Item>,
    /// None where it does not open: the news then lasts as long as the daemon.
    file: Option<StateFile<Vec<Item>>>,
}

impl Untaken {
    /// Writes down what is not told. News in a file that does not save is told all the same, unless the daemon ends.
    fn save(&mut self) {
        let Some(file) = &mut self.file else { return };
        let untold: Vec<Item> = self
            .kept
            .iter()
            .chain(&self.taken)
            .chain(&self.waiting)
            .cloned()
            .collect();
        if let Err(error) = file.save(&untold) {
            tracing::warn!(%error, "co watch.github: news not told yet did not save; a restart loses it");
        }
    }
}

impl Waiting {
    /// With the news the last daemon left in the file at `untold`. A file that does not read is set aside.
    pub(crate) fn of(untold: PathBuf) -> Waiting {
        let opened = StateFile::<Vec<Item>>::open(untold.clone()).or_else(|error| {
            tracing::error!(%error, "co watch.github: the news left at the last end does not read");
            if let Err(error) = fs::rename(&untold, untold.with_extension("unread")) {
                tracing::error!(%error, "co watch.github: the file that does not read stands where it was");
            }
            StateFile::open(untold)
        });
        let file = opened
            .inspect_err(|error| tracing::error!(%error, "co watch.github: no news is kept over a restart"))
            .ok();
        let waiting = file.iter().flat_map(StateFile::state).cloned().collect();
        Waiting {
            news: Mutex::new(Untaken {
                waiting,
                taken: None,
                kept: VecDeque::new(),
                file,
            }),
            came: Condvar::new(),
        }
    }

    /// The worker told what it took, but for `kept`.
    pub(crate) fn told(&self, kept: VecDeque<Item>) {
        let mut news = self.news.lock().whole();
        news.taken = None;
        news.kept = kept;
        news.save();
    }

    /// Queues `news` unless it waits already.
    pub(crate) fn add(&self, news: Item) -> Result<(), Full> {
        let mut untaken = self.news.lock().whole();
        if untaken.waiting.iter().any(|held| held.same(&news)) {
            return Ok(());
        }
        if untaken.waiting.len() >= WAITING {
            return Err(Full);
        }
        untaken.waiting.push_back(news);
        untaken.save();
        self.came.notify_one();
        Ok(())
    }

    /// The oldest news, once some waits; none when `rests` passes first.
    pub(crate) fn next(&self, rests: Option<Duration>) -> Option<Item> {
        let until = rests.map(|rests| Instant::now() + rests);
        let mut untaken = self.news.lock().whole();
        loop {
            if let Some(news) = untaken.waiting.pop_front() {
                untaken.taken = Some(news.clone());
                return Some(news);
            }
            let Some(until) = until else {
                untaken = self.came.wait(untaken).whole();
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            let woken = self.came.wait_timeout(untaken, left);
            (untaken, _) = woken.whole();
        }
    }
}
