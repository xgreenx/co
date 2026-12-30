//! Who opened the requests that rows of the open plans review: one that someone outside the company opened is recorded in
//! the task whose plan names it, since the owner's stop holds no review of it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    PrOutside,
    PullRequestRef,
};
use co_github::GitHub;
use co_store::{
    settings::Settings,
    store::Store,
    task::{
        LoadError,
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

/// How long a new row may wait for its request's opener.
const PACE: Duration = Duration::from_secs(60);
/// How long a request that GitHub does not show is not asked for again.
const HIDDEN: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty that asks GitHub who opened each request that a row reviews.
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
}

impl<G> Openers<G> {
    /// Each request that an open row reviews and whose opener is not known, with the tasks whose plans name it;
    /// none that is [hidden](Openers::hidden).
    fn unknown(&self) -> Result<BTreeMap<PullRequestRef, BTreeSet<String>>, LoadError> {
        let mut unknown = BTreeMap::<_, BTreeSet<String>>::new();
        for task in self.store.tasks()?.tasks.iter().filter(|task| task.open()) {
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
        self.hidden
            .retain(|_, asked| now.duration_since(*asked).unsigned_abs() < HIDDEN);
        for (pr, tasks) in self.unknown()? {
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
        Ok(Vec::new())
    }
}
