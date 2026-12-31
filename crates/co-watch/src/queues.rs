//! `co queue` answered from what the daemon keeps of the open requests: it asks GitHub nothing.

use std::{
    fmt,
    sync::Arc,
};

use co_core::{
    PullRequestRef,
    daemon::{
        Route,
        Serves,
    },
};
use co_store::{
    queue::{
        Queue,
        QueueError,
    },
    settings::Settings,
    store::ReadStore,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    next::Behind,
    standings::OpenRequests,
};

/// `store.queue`: `co queue` in either form.
pub struct QueueRoute;

impl Route for QueueRoute {
    const NAME: &'static str = "store.queue";
    type Ask = ();
    type Answer = Queued;
    const WRITES: bool = false;
}

/// The queue as `co queue` prints it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    /// The queue.
    #[serde(flatten)]
    pub queue: Queue,
    /// How far what GitHub told is behind; none while it is fresh.
    #[serde(default)]
    pub behind: Option<Behind>,
}

/// The queue's lines, then how old they are where that is told.
impl fmt::Display for Queued {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.queue.fmt(f)?;
        match &self.behind {
            Some(behind) => writeln!(f, "{behind}"),
            None => Ok(()),
        }
    }
}

/// The daemon's answer to [`QueueRoute`].
pub struct Queues {
    /// The store.
    pub store: Arc<ReadStore>,
    /// What GitHub last told of the open requests, which earlier verdicts count among it.
    pub standings: Arc<OpenRequests>,
    /// What the standing members never take.
    pub settings: Settings,
}

impl Serves for Queues {
    type Route = QueueRoute;
    type Error = QueueError;

    fn serve(&self, (): ()) -> Result<Queued, QueueError> {
        let told = self.standings.told();
        let set = self.settings.now();
        let draft = |pr: &PullRequestRef| {
            let ci = told.of(pr).and_then(|standing| standing.ci.as_ref());
            ci.is_some_and(|ci| ci.draft)
        };
        Ok(Queued {
            queue: Queue::read(
                &self.store,
                &set.limits,
                (&mut told.carried(), &told.by(&set.config)),
                &draft,
            )?,
            behind: Behind::of(&told, self.store.now()),
        })
    }
}
