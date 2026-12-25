//! The releases that rows wait for: each one GitHub shows as published is recorded in the task whose plan names it, and
//! a lead hears of one in a repository that GitHub does not show.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use co_core::{MANAGER, Published, ReleaseRef, Routing, WATCHER};
use co_github::{GitHub, GitHubError, NoCarry};
use co_messages::messages::record::Wake;
use co_store::roster::{Roster, RosterError, Session};
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, TaskFile, Tasks as _};
use co_store::{Plan, What};
use jiff::Timestamp;
use thiserror::Error;

use crate::duty::{Duty, Tell};

/// How long a release may be out before the rows that wait for it hear.
const PACE: Duration = Duration::from_secs(60 * 60);

/// Why a pass did not end.
#[derive(Debug, Error)]
pub enum PublishedError {
    /// A task or its plan does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The staff's log does not read.
    #[error(transparent)]
    Staff(#[from] RosterError),
}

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
        awaited.retain(|release, _| tasks.iter().all(|task| !task.published.contains(release) || task.open()));
        Ok(awaited)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Releases<G> {
    const NAME: &'static str = "published";

    /// The releases whose repository GitHub did not show, each told to a lead.
    type Told = BTreeSet<ReleaseRef>;
    type Error = PublishedError;

    fn every(&self, _: Timestamp) -> Duration {
        PACE
    }

    /// A release that does not read is asked for again at the next pass. Its lead hears once that GitHub does not show its
    /// repository, and once more where it was shown in between.
    fn pass(&mut self, hidden: &mut BTreeSet<ReleaseRef>, _: Timestamp) -> Result<Vec<Tell>, PublishedError> {
        let awaited = self.awaited()?;
        hidden.retain(|release| awaited.contains_key(release));
        let mut tells = Vec::new();
        for (release, task) in awaited {
            let read = self.github.published(&release);
            let read = if matches!(read, Err(GitHubError::Failed { .. })) { Ok(true) } else { read };
            match read {
                Ok(false) => {
                    hidden.remove(&release);
                }
                Ok(true) => {
                    hidden.remove(&release);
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
                Err(GitHubError::Unreadable { repo }) => {
                    if hidden.insert(release.clone()) && task.is_empty() {
                        let roster = Roster::of(&*self.store)?;
                        let task = self.store.load(&task)?;
                        let lead = task.standing_lead(&roster).unwrap_or(MANAGER);
                        let text = format!(
                            "{}: a row of its plan waits for `{release}`, and GitHub shows `co` no repository {repo}. The \
                             row waits for good: have the repository opened to `co`, or name something else in the plan.",
                            task.id
                        );
                        tells.push(Tell::ask(lead, text, Wake::Now));
                    }
                }
                Err(error) => tracing::warn!(%error, %release, %task, "a release that a row waits for did not read"),
            }
        }
        Ok(tells)
    }
}
