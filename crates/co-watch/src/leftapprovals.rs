//! The company's approvals from the owner's account that no run stands behind any more, as after one that died between
//! the approval and the merge: each is taken back.

use std::{
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    MANAGER,
    PullRequestRef,
    Repo,
    Sha,
    company::OWNER,
};
use co_github::{
    ActError,
    Acting,
};
use co_messages::messages::record::Wake;
use co_store::{
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::Timestamp;

use crate::{
    duty::{
        Duty,
        Tell,
    },
    tried::{
        Tried,
        Tries,
        TryKey,
    },
};

/// How long an approval that a dead run left can stand.
const EVERY: Duration = Duration::from_secs(600);

/// Takes left approvals back in the repositories where the company gives them.
pub struct LeftApprovals<'a, A> {
    /// Reads GitHub and dismisses there.
    pub acting: &'a A,
    /// Where a manager's merge approves from the owner's account.
    pub repos: &'a [Repo],
}

/// What came of looking at one pull request: the commits whose approvals were taken back, or why that is not known.
pub struct Looked<'t> {
    /// The pull request.
    pub pr: &'t PullRequestRef,
    /// The commits.
    pub taken: Result<Vec<Sha>, ActError>,
}

impl<A: Acting> LeftApprovals<'_, A> {
    /// Takes back what was left on each pull request that `tasks` link and that is not known to have ended.
    pub fn take_back<'t>(&self, tasks: &'t [Arc<Task>]) -> Vec<Looked<'t>> {
        let open = tasks.iter().flat_map(|task| task.unsettled_prs());
        let named = open.filter(|pr| self.repos.contains(&pr.repo));
        let looked = named.map(|pr| Looked {
            pr,
            taken: self.acting.take_back_left(pr),
        });
        looked.collect()
    }
}

impl fmt::Display for Looked<'_> {
    /// A line for each approval that was taken back, and one where that failed; nothing where none stood.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pr = self.pr;
        match &self.taken {
            Ok(heads) => heads.iter().try_for_each(|head| {
                writeln!(
                    f,
                    "took back the approval of {head} on {pr} from {OWNER}'s account: the run that gave it ended without \
                     a merge"
                )
            }),
            Err(error) => writeln!(
                f,
                "whether an approval from {OWNER}'s account was left on {pr} is not known: {error}"
            ),
        }
    }
}

/// The duty: takes them back while no manager merges.
pub struct LeftApprovalsDuty<A> {
    /// Reads GitHub and dismisses there.
    pub acting: A,
    /// Where a manager's merge approves from the owner's account.
    pub repos: Vec<Repo>,
    /// The tasks, whose links are looked at.
    pub store: Arc<ReadStore>,
    /// What the last pass looked at.
    pub tried: Vec<Tried>,
}

impl<A: Acting + Send + 'static> Duty for LeftApprovalsDuty<A> {
    const NAME: &'static str = "left-approvals";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = ();
    type Error = StoreError;

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, StoreError> {
        let tasks = self.store.tasks()?.tasks;
        let (mut tries, mut said) = (Tries::default(), String::new());
        let left = LeftApprovals {
            acting: &self.acting,
            repos: &self.repos,
        };
        for looked in left.take_back(&tasks) {
            let what = format!(
                "the look for an approval that a dead run left on {}",
                looked.pr
            );
            tries.add(
                TryKey::of("approval", looked.pr),
                what,
                MANAGER,
                looked.taken.as_ref().err().map(ToString::to_string),
            );
            if looked.taken.is_ok() {
                said += &looked.to_string();
            }
        }
        self.tried = tries.all();
        if said.is_empty() {
            return Ok(Vec::new());
        }
        let text = format!(
            "**An approval was left standing, and `co` dismissed it.** Merge anew what still should.\n{said}"
        );
        Ok(vec![Tell::notice(MANAGER, text, Wake::Now)])
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
