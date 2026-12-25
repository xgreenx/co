//! The releases that rows wait for: each one GitHub shows as published is recorded in the task whose plan names it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Published, ReleaseRef, Routing, WATCHER};
use co_github::{GitHub, NoCarry};
use co_store::roster::Session;
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, TaskFile, Tasks as _};
use co_store::{Plan, What};
use jiff::Timestamp;

use crate::duty::{Duty, Tell};

/// How long a release may be out before the rows that wait for it hear.
const PACE: Duration = Duration::from_secs(60 * 60);

/// The duty that asks GitHub for the releases that open plans name.
pub struct Releases<G> {
    /// The store, whose plans it reads and whose logs it writes.
    pub store: Arc<Store>,
    /// Where a release is out.
    pub github: Arc<G>,
    /// The company's routes, as each write to a task takes them.
    pub routing: Routing,
}

impl<G> Releases<G> {
    /// Each release that an open plan names and no log has as out, with the first task that names it.
    fn awaited(&self) -> Result<BTreeMap<ReleaseRef, String>, LoadError> {
        let tasks = self.store.tasks()?.tasks;
        let mut awaited = BTreeMap::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let rows = Plan::from(self.store.text(&task.id, TaskFile::Plan)?.as_str()).rows();
            for need in rows.into_iter().filter(|row| !row.closed()).flat_map(|row| row.needs) {
                if let What::Release(release) = need.what {
                    awaited.entry(release).or_insert_with(|| task.id.clone());
                }
            }
        }
        awaited.retain(|release, _| tasks.iter().all(|task| !task.published.contains(release)));
        Ok(awaited)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Releases<G> {
    const NAME: &'static str = "published";

    type Told = ();
    type Error = LoadError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    /// A release that does not read is logged and asked for again at the next pass.
    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, LoadError> {
        for (release, task) in self.awaited()? {
            match self.github.published(&release) {
                Ok(false) => {}
                Ok(true) => {
                    let writer = Writer {
                        session: &Session {
                            id: WATCHER.to_owned(),
                            claude: None,
                        },
                        routing: &self.routing,
                        carry: &mut NoCarry,
                    };
                    let body = Published { release }.into();
                    self.store.append(&task, |_| Ok::<_, LoadError>(body), writer, None)?;
                }
                Err(error) => tracing::warn!(%error, %release, %task, "a release that a row waits for did not read"),
            }
        }
        Ok(Vec::new())
    }
}
