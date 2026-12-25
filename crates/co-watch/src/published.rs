//! The releases that rows and parked asks wait for: each one GitHub shows as published is recorded in the task whose
//! plan names it and returns the asks parked until it, and a lead hears of one in a repository that GitHub does not show.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use co_core::{MANAGER, Published, ReleaseRef, Routing, WATCHER};
use co_github::{GitHub, GitHubError, NoCarry};
use co_messages::messages::mailroom::MailroomError;
use co_messages::messages::record::Wake;
use co_messages::messages::room::Room;
use co_store::roster::{Roster, RosterError, Session};
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, TaskFile, Tasks as _};
use co_store::{Need, Needed, Plan, Stands, What};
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
    /// The return of a parked ask did not log.
    #[error(transparent)]
    Log(#[from] MailroomError),
}

/// The duty that asks GitHub for the releases that open plans name and that asks are parked until.
pub struct Releases<G> {
    /// The store, whose plans it reads and whose logs it writes.
    pub store: Arc<Store>,
    /// Where a release is out.
    pub github: Arc<G>,
    /// The company's messages, whose asks may be parked until a release.
    pub room: Arc<Room>,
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

impl<G: GitHub> Releases<G> {
    /// Returns each ask parked until a release that is out, or that lies in a repository GitHub does not show, which
    /// nobody then hears of. One that did not read stays parked until the next pass.
    fn parked(&self, now: Timestamp) -> Result<(), MailroomError> {
        let needs: Vec<Need> = self.room.read(|mailroom| mailroom.needs().cloned().collect());
        let stands = |need: Need| {
            let What::Release(release) = &need.what else {
                return None;
            };
            let stands = match self.github.published(release) {
                Ok(true) => Stands::Done,
                Ok(false) => return None,
                Err(GitHubError::Unreadable { .. }) => Stands::Unknown,
                Err(error) => {
                    tracing::warn!(%error, %release, "a release that an ask waits for did not read");
                    return None;
                }
            };
            Some(Needed { need, stands })
        };
        let over: Vec<Needed> = needs.into_iter().filter_map(stands).collect();
        self.room.meet(&over, now.into())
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
    fn pass(&mut self, hidden: &mut BTreeSet<ReleaseRef>, now: Timestamp) -> Result<Vec<Tell>, PublishedError> {
        self.parked(now)?;
        let awaited = self.awaited()?;
        hidden.retain(|release| awaited.contains_key(release));
        let mut tells = Vec::new();
        for (release, task) in awaited {
            match self.github.published(&release) {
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
                    if hidden.insert(release.clone()) {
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
