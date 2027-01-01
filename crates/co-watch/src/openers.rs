//! Who opened the requests that the open tasks link or review: one that someone outside the company opened is recorded in the
//! task, since the owner's stop holds no review of it, and whether that is a coworker, whom GitHub names one of the
//! repository's own people.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    PrCoworkers,
    PrOutside,
    PullRequestRef,
};
use co_github::{
    Answers,
    GitHub,
};
use co_store::{
    settings::Settings,
    store::Store,
    task::{
        LoadError,
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::{
    awaited::Awaited as _,
    duty::{
        Duty,
        PassError,
        Tell,
    },
};

/// Requests, each with the tasks that name it.
type Requests = BTreeMap<PullRequestRef, BTreeSet<String>>;

/// How long a new row may wait for its request's opener.
const PACE: Duration = Duration::from_secs(60);
/// How long a request that GitHub does not show, or a stranger's, is not asked for again.
const HIDDEN: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty that asks GitHub who opened each request that a row reviews, and whether whoever did from outside is a coworker.
pub struct Openers<G> {
    /// The store, whose plans it reads and whose logs it writes.
    pub store: Arc<Store>,
    /// Who opened a request.
    pub github: Arc<G>,
    /// The company's routes, as each write to a task takes them.
    pub settings: Settings,
    /// The requests that the company opened: nobody else ever opened one of them.
    pub ours: BTreeSet<PullRequestRef>,
    /// The requests that GitHub answered it does not show, as a mistyped link is, and when each was asked for.
    pub hidden: BTreeMap<PullRequestRef, Timestamp>,
    /// The requests of strangers, and when each was looked at: a stranger may be invited later.
    pub strangers: BTreeMap<PullRequestRef, Timestamp>,
}

impl<G> Openers<G> {
    /// Each request that an open row reviews and whose opener is not known, with the tasks whose plans name it;
    /// none that is [hidden](Openers::hidden).
    fn unknown(&self, tasks: &[Arc<Task>]) -> Result<Requests, LoadError> {
        let mut unknown = Requests::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let rows = self.store.plan(&task.id)?.open_rows();
            let named = rows.iter().filter_map(|row| row.review_of());
            let known = |pr: &PullRequestRef| {
                task.outside.contains_key(pr)
                    || self.ours.contains(pr)
                    || self.hidden.contains_key(pr)
            };
            for pr in named.filter(|pr| !known(pr)) {
                unknown.entry(pr).or_default().insert(task.id.clone());
            }
        }
        Ok(unknown)
    }

    /// Each open request that somebody outside opened and of whom it is not known whether they are a coworker, with its tasks.
    fn unplaced(&self, tasks: &[Arc<Task>]) -> Requests {
        let mut unplaced = Requests::new();
        for task in tasks.iter().filter(|task| task.open()) {
            for (change, _) in &task.outside {
                let Some(pr) = change.pull_request() else {
                    continue;
                };
                if !task.settled.contains_key(change)
                    && !task.is_coworkers(change)
                    && !self.strangers.contains_key(pr)
                {
                    unplaced
                        .entry(pr.clone())
                        .or_default()
                        .insert(task.id.clone());
                }
            }
        }
        unplaced
    }

    /// Writes down which of `unplaced`, all from outside, are a coworker's, asked in one call.
    fn places(&mut self, unplaced: Requests, now: Timestamp) -> Result<(), PassError>
    where
        G: GitHub,
    {
        if unplaced.is_empty() {
            return Ok(());
        }
        let asked: Vec<PullRequestRef> = unplaced.keys().cloned().collect();
        let heads = match Answers::past_limit(self.github.heads(&asked), &asked) {
            Ok(heads) => heads.apart().0,
            Err(error) => {
                tracing::warn!(%error, "co_watch::openers::Openers::places: whether coworkers opened the requests from outside is not known");
                return Ok(());
            }
        };
        for (pr, tasks) in unplaced {
            // One that GitHub did not give is asked for again, and keeps no other from its answer.
            let Some(head) = heads.get(&pr) else {
                tracing::warn!(%pr, "co_watch::openers::Openers::places: whether a coworker opened it is not known");
                continue;
            };
            if !head.member {
                self.strangers.insert(pr, now);
                continue;
            }
            for task in tasks {
                let theirs = PrCoworkers { url: pr.clone() };
                self.store.came(
                    &task,
                    theirs.into(),
                    &self.settings.now().config.routing,
                )?;
            }
        }
        Ok(())
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Openers<G> {
    const NAME: &'static str = "openers";
    const EVERY: Duration = PACE;
    /// It tells nobody.
    const WAITS: bool = false;

    type Told = ();
    type Error = PassError;

    /// A call that GitHub does not answer is made again at the next pass, one for a request that it does not show a day
    /// later; the stop holds the review until then.
    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, PassError> {
        let is_new =
            |asked: &Timestamp| now.duration_since(*asked).unsigned_abs() < HIDDEN;
        self.hidden.retain(|_, asked| is_new(asked));
        self.strangers.retain(|_, asked| is_new(asked));
        let listing = self.store.tasks()?;
        let mut unplaced = self.unplaced(&listing.tasks);
        for (pr, tasks) in self.unknown(&listing.tasks)? {
            let request = match self.github.pull_request(
                Some(&pr.to_string()),
                None,
                self.store.root(),
            ) {
                Ok(request) => request,
                Err(error) => {
                    tracing::warn!(%error, %pr, "co_watch::openers::Openers::pass: the opener of a reviewed request is not known");
                    if error.answered() {
                        self.hidden.insert(pr, now);
                    }
                    continue;
                }
            };
            if !request.outside() {
                self.ours.insert(pr);
                continue;
            }
            unplaced
                .entry(pr.clone())
                .or_default()
                .extend(tasks.clone());
            for task in tasks {
                let opened = PrOutside {
                    url: pr.clone(),
                    author: request.author.to_string(),
                };
                self.store.came(
                    &task,
                    opened.into(),
                    &self.settings.now().config.routing,
                )?;
            }
        }
        self.places(unplaced, now)?;
        Ok(Vec::new())
    }
}
