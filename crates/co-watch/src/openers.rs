//! Who opened the requests that rows of the open plans review: one that someone outside the company opened is recorded in
//! the task whose plan names it, since the owner's stop holds no review of it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use co_core::{PrOutside, PullRequestRef};
use co_github::GitHub;
use co_store::settings::Settings;
use co_store::store::Store;
use co_store::task::{LoadError, Tasks as _};
use jiff::Timestamp;

use crate::awaited::Awaited as _;
use crate::duty::{Duty, PassError, Tell};

/// How long a new row may wait for its request's opener.
const PACE: Duration = Duration::from_secs(60);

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
}

impl<G> Openers<G> {
    /// Each request that an open row reviews and whose opener is not known, with the tasks whose plans name it.
    fn unknown(&self) -> Result<BTreeMap<PullRequestRef, BTreeSet<String>>, LoadError> {
        let mut unknown = BTreeMap::<_, BTreeSet<String>>::new();
        for task in self.store.tasks()?.tasks.iter().filter(|task| task.open()) {
            let rows = self.store.plan(&task.id)?.open_rows();
            let named = rows.iter().filter_map(|row| row.review_of());
            for pr in named.filter(|pr| !task.outside.contains_key(pr) && !self.ours.contains(pr)) {
                unknown.entry(pr).or_default().insert(task.id.clone());
            }
        }
        Ok(unknown)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Openers<G> {
    const NAME: &'static str = "openers";
    const EVERY: Duration = PACE;

    type Told = ();
    type Error = PassError;

    /// A request that does not read is asked for again at the next pass, and the stop holds its review until then.
    fn pass(&mut self, (): &mut (), _now: Timestamp) -> Result<Vec<Tell>, PassError> {
        for (pr, tasks) in self.unknown()? {
            let request = match self.github.pull_request(Some(&pr.to_string()), None, self.store.root()) {
                Ok(request) => request,
                Err(error) => {
                    tracing::warn!(%error, %pr, "co_watch::openers::Openers::pass: who opened a request that a row reviews is not known");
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
                self.store
                    .came(&task, opened.into(), &self.settings.now().config.routing)?;
            }
        }
        Ok(Vec::new())
    }
}
