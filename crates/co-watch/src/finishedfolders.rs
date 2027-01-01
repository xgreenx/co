//! The duty that ends the members' folders of work that is done, and asks an owner who reads letters once of each that only
//! they can end.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    path::Path,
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
    msg::notices::WatcherSends,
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
    /// Knows whose letters go to a lead, who can't judge another member's folder.
    pub sends: WatcherSends,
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
        let owners = self.owners()?;
        // One of a member who reads no letters is listed at each round.
        told.asked.retain(|name, _| {
            let beside = Path::new(name).parent().and_then(Path::file_name);
            let owner = beside.and_then(OsStr::to_str);
            owner.is_some_and(|owner| owners.contains_key(owner))
        });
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
        let mut asks: BTreeMap<&str, Vec<Asks>> = BTreeMap::new();
        for ask in round.asks {
            if let Some(session) = owners.get(&ask.owner)
                && told.asked.get(&ask.name) != Some(&ask.ino)
            {
                asks.entry(session).or_default().push(ask);
            }
        }
        let mut tells = Vec::new();
        for (session, asks) in asks {
            let text = FinishedFolders::text(&asks);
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

    /// The session of each member who reads a letter about their folders, by name.
    fn owners(&self) -> Result<BTreeMap<String, String>, FinishedError> {
        let (names, sessions): (Vec<_>, Vec<_>) = self
            .staff
            .read(|_, roster| {
                let members = roster.members().iter();
                members
                    .map(|member| (member.name.clone(), member.session.clone()))
                    .unzip()
            })
            .map_err(PassError::from)?;
        let workers = self.sends.workers(&sessions).map_err(PassError::from)?;
        let owners = names.into_iter().zip(&sessions);
        let owners = owners.filter(|(_, session)| !workers.contains(session.as_str()));
        Ok(owners
            .map(|(name, session)| (name, session.clone()))
            .collect())
    }

    /// What an owner reads of their folders in `asks`.
    fn text(asks: &[Asks]) -> String {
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
            "**Say of each of these folders of yours whether it may go.** Its work is over, and what it holds is saved nowhere \
             else:\n{}{more}An empty file `{GIVEN_UP}` in it lets it go with all it holds. A line in its file `{REASON}` says \
             why it stays. Without either it stays too, and you are not asked again.",
            named.collect::<String>()
        )
    }
}
