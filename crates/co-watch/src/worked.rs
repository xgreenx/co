//! Where members work, with an open request there or without one: each repository that one ran something in, or that a
//! branch was pushed to.

use std::collections::BTreeMap;

use co_core::Repo;
use co_run::{
    Runs,
    RunsError,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

/// How long a repository stays in work after the last run or push there: as long as an index stays that nothing needs.
const STAYS: SignedDuration = SignedDuration::from_hours(4 * 24);

/// When each repository was last worked in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkedIn {
    last: BTreeMap<Repo, Timestamp>,
    /// When the newest run was added that was read of the queue.
    read_to: Option<Timestamp>,
}

impl WorkedIn {
    /// When `repo` was last worked in; none where that is longer ago than it stays in work.
    pub(crate) fn last(&self, repo: &Repo) -> Option<Timestamp> {
        self.last.get(repo).copied()
    }

    /// The repositories in work.
    pub(crate) fn repositories(&self) -> impl Iterator<Item = &Repo> {
        self.last.keys()
    }

    /// Lets go each repository that nobody worked in for long enough before `now`.
    pub(crate) fn let_go(&mut self, now: Timestamp) {
        self.last.retain(|_, last| *last + STAYS > now);
    }

    /// Takes in that somebody worked in `repo` at `at`.
    pub(crate) fn note(&mut self, repo: Repo, at: Timestamp) {
        let last = self.last.entry(repo).or_insert(at);
        *last = at.max(*last);
    }

    /// Takes in the runs of the queue that were added since the last look, or in the time before `now` that counts.
    pub(crate) fn note_runs(
        &mut self,
        runs: &Runs,
        now: Timestamp,
    ) -> Result<(), RunsError> {
        let counts = now - STAYS;
        let since = self.read_to.map_or(counts, |read_to| read_to.max(counts));
        for run in runs.added_since(since.into())? {
            let added = Timestamp::from(run.added);
            self.read_to = self.read_to.max(Some(added));
            if let Some(repo) = run.what.repo {
                self.note(repo, added);
            }
        }
        Ok(())
    }
}
