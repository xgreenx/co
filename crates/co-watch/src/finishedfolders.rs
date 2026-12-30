//! The duty that ends the members' folders of work that is done, and asks an owner once of each that only they can end.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
    time::Duration,
};

use co_disk::{
    Asks,
    EndsFolders,
    GIVEN_UP,
    REASON,
    Work,
};
use co_github::GitHub;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_run::{
    Runs,
    RunsError,
};
use co_store::{
    store::ReadStore,
    task::{
        Of,
        Task,
        Tasks as _,
    },
};
use co_sys::Bytes;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    PassError,
    Tell,
};

/// How many folders a message names at most.
const NAMED: usize = 20;

/// The duty over the members' folders.
pub struct FinishedFolders {
    /// What goes over them.
    pub ends: Arc<dyn EndsFolders>,
    /// Says how the pull request of each stands.
    pub github: Arc<dyn GitHub + Send + Sync>,
    /// Who is on the staff, and their tasks.
    pub staff: Arc<KeptStaff>,
    /// The store, whose plans have the rows.
    pub store: Arc<ReadStore>,
    /// The queue, whose runs read clones.
    pub runs: Runs,
}

/// What the duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FinishedTold {
    /// The folders whose owners were asked, by name, each with its number on the disk.
    #[serde(default)]
    pub asked: BTreeMap<String, u64>,
}

/// Why a pass failed, so that no folder went.
#[derive(Debug, thiserror::Error)]
pub enum FinishedError {
    /// The staff, a plan or the disk did not read.
    #[error(transparent)]
    Pass(#[from] PassError),
    /// The queue did not read.
    #[error(transparent)]
    Runs(#[from] RunsError),
}

impl Duty for FinishedFolders {
    const NAME: &'static str = "finished-folders";
    const EVERY: Duration = Duration::from_secs(4 * 3600);

    type Told = FinishedTold;
    type Error = FinishedError;

    fn pass(
        &mut self,
        told: &mut FinishedTold,
        _now: Timestamp,
    ) -> Result<Vec<Tell>, FinishedError> {
        let work = self.work()?;
        let round = self.ends.round(&work, &told.asked, &*self.github);
        let Some(round) = round.map_err(PassError::from)? else {
            return Ok(Vec::new());
        };
        for gone in round.ends.iter().filter(|_| !round.only_names) {
            tracing::info!(folder = %gone.name, why = %gone.why, bytes = %Bytes(gone.bytes.unwrap_or_default()), "co_watch::finishedfolders::FinishedFolders::pass: a folder went");
        }
        if round.only_names {
            return Ok(Vec::new());
        }
        for gone in &round.ends {
            told.asked.remove(&gone.name);
        }
        let mut asks: BTreeMap<String, Vec<Asks>> = BTreeMap::new();
        for ask in round.asks {
            if told.asked.get(&ask.name) != Some(&ask.ino) {
                asks.entry(ask.owner.clone()).or_default().push(ask);
            }
        }
        let asks = self.staff.read(|_, roster| {
            let of = asks.into_iter().filter_map(|(owner, asks)| {
                Some((roster.member(&owner)?.session.clone(), owner, asks))
            });
            of.collect::<Vec<_>>()
        });
        let mut tells = Vec::new();
        for (session, owner, asks) in asks.map_err(PassError::from)? {
            let text = FinishedFolders::text(&owner, &asks);
            tells.push(Tell::act(session, text, Wake::Ride));
            told.asked
                .extend(asks.into_iter().map(|ask| (ask.name, ask.ino)));
        }
        Ok(tells)
    }
}

impl FinishedFolders {
    /// The work that goes on now.
    fn work(&self) -> Result<Work, FinishedError> {
        let tasks: Vec<Task> = self
            .staff
            .read(|index, _| index.open().cloned().collect())
            .map_err(PassError::from)?;
        let mut requests = BTreeSet::new();
        let mut rows = Vec::new();
        for task in tasks {
            let plan = self.store.plan(&task.id).map_err(PassError::from)?;
            for row in plan.open_rows() {
                let of = task.requests_of(row.id(), Of::Any);
                requests.extend(of.filter_map(|change| change.pull_request().cloned()));
                rows.push(row.line.clone());
            }
        }
        let runs = self.runs.unsettled()?.into_iter();
        let queued = runs
            .filter(|run| run.state.open())
            // A clone that is gone has nothing to keep.
            .filter_map(|run| run.entry.what.clone.canonicalize().ok());
        Ok(Work {
            queued: queued.collect(),
            requests,
            rows,
        })
    }

    /// What is asked of the folders of `owner` in `asks`, of them or, by the name of a worker, of a lead.
    fn text(owner: &str, asks: &[Asks]) -> String {
        let named = asks.iter().take(NAMED).map(|ask| {
            let unsaved = ask.unsaved.as_deref();
            let unsaved = unsaved.unwrap_or("no repository on GitHub has it");
            format!("- `{}`, {}: {unsaved}\n", ask.name, Bytes(ask.bytes))
        });
        let more = match asks.len().saturating_sub(NAMED) {
            0 => String::new(),
            more => format!("- and {more} smaller: `co disk --finished` names each\n"),
        };
        format!(
            "**Say of each of these folders of {owner} whether it may go.** Its work is over, and what it holds is saved nowhere \
             else:\n{}{more}An empty file `{GIVEN_UP}` in it lets it go with all it holds. A line in its file `{REASON}` says \
             why it stays. Without either it stays too, and you are not asked again.",
            named.collect::<String>()
        )
    }
}
