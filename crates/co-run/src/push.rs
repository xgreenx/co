//! What a run has to do with a push of its commit, and what the checks of a push came to.

use std::{
    collections::BTreeSet,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Repo,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    entry::{
        Entry,
        Out,
        State,
    },
    runs::{
        GRACE,
        Runs,
        RunsError,
        Seen,
    },
};

/// What a run is to a push of its commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OfPush {
    /// It has the commit checked, then sends it here.
    Sends(Target),
    /// It is one of the checks that this run waits for.
    Checks(u64),
}

/// Where a push goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// The remote's address.
    pub remote: String,
    /// The refs that it sets there.
    pub refs: BTreeSet<String>,
}

impl Target {
    /// Whether the two set a ref of one remote.
    fn meets(&self, other: &Target) -> bool {
        self.remote == other.remote && !self.refs.is_disjoint(&other.refs)
    }
}

/// What lets a commit go to its remote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cleared {
    /// Each check passed.
    Passed,
    /// Nothing checked it, for this reason.
    Unchecked(String),
}

/// Since when the other machine takes none of some runs.
#[derive(Debug, Default)]
pub struct Silence(Option<Instant>);

impl Silence {
    /// How long it lasts at `now`, as `runs` stand then. A run that goes there ends it.
    pub fn lasts(&mut self, runs: &[Seen], now: Instant) -> Duration {
        let mut open = runs.iter().filter(|seen| seen.state.open());
        let is_taken = open.clone().any(|seen| seen.state == State::Running);
        let is_silent = !is_taken && open.any(|seen| seen.entry.shut.is_some());
        self.0 = is_silent.then(|| self.0.unwrap_or(now));
        self.0
            .map_or(Duration::ZERO, |since| now.duration_since(since))
    }
}

impl Entry {
    /// Where it sends its commit; none for a run that pushes nothing.
    pub fn target(&self) -> Option<&Target> {
        match self.what.push.as_ref()? {
            OfPush::Sends(target) => Some(target),
            OfPush::Checks(_) => None,
        }
    }

    /// The run whose push it is a check of.
    pub fn check_of(&self) -> Option<u64> {
        match self.what.push.as_ref()? {
            OfPush::Checks(push) => Some(*push),
            OfPush::Sends(_) => None,
        }
    }
}

impl Runs {
    /// The newest run that cleared `commit` of `repo` for a push, and how; none among those added since `since`.
    pub fn cleared(
        &self,
        repo: &Repo,
        commit: &Sha,
        since: At,
    ) -> Result<Option<(Entry, Cleared)>, RunsError> {
        let mut newest = self.newest()?.take_while(|entry| entry.added >= since);
        Ok(newest.find_map(|entry| {
            let own = entry.what.repo.as_ref() == Some(repo)
                && entry.what.commit.as_ref() == Some(commit);
            let cleared = entry.cleared.clone().filter(|_| own)?;
            Some((entry, cleared))
        }))
    }

    /// The checks that the push of run `push` waited for.
    pub fn checks_of(&self, push: u64) -> Result<Vec<Entry>, RunsError> {
        let later = self.only(push, |_| true)?.into_iter();
        let checks = later.filter(|seen| seen.entry.check_of() == Some(push));
        Ok(checks.map(|seen| seen.entry).collect())
    }

    /// What a reader of `commit` of `repo` is told of the checks before its push; none where it had none since `since`.
    pub fn checks_told(
        &self,
        repo: &Repo,
        commit: &Sha,
        since: At,
    ) -> Result<Option<String>, RunsError> {
        let Some((push, cleared)) = self.cleared(repo, commit, since)? else {
            return Ok(None);
        };
        Ok(Some(match cleared {
            Cleared::Unchecked(why) => format!("it was pushed unchecked: {why}\n"),
            Cleared::Passed => {
                let checks = self.checks_of(push.id)?;
                let checks: Vec<String> = checks
                    .iter()
                    .map(|check| format!("`{}`", check.what.said()))
                    .collect();
                format!(
                    "these passed on this commit before its push, in run {}, so nobody runs them again: {}\n",
                    push.id,
                    checks.join(", ")
                )
            }
        }))
    }

    /// The runs that still have a commit checked for a push that sets a ref of `target`.
    pub fn pushing(&self, target: &Target) -> Result<Vec<Seen>, RunsError> {
        let mut open = self.unsettled()?;
        open.retain(|seen| {
            seen.state.open() && seen.entry.target().is_some_and(|own| own.meets(target))
        });
        Ok(open)
    }

    /// The checks of the push that run `push` makes which are not over.
    pub fn checking(&self, push: u64) -> Result<Vec<Seen>, RunsError> {
        let mut open = self.only(push, |_| true)?;
        open.retain(|seen| seen.state.open() && seen.entry.check_of() == Some(push));
        Ok(open)
    }

    /// Takes run `id` out, with each check that it waits for where it is a push. False when something they started goes on.
    pub fn take_out_whole(&self, id: u64, out: &Out) -> Result<bool, RunsError> {
        let mut gone = self.take_out(id, out, GRACE)?;
        for check in self.checking(id)? {
            gone &= match self.take_out(check.entry.id, out, GRACE) {
                // It ended meanwhile.
                Err(RunsError::Over { .. }) => true,
                taken => taken?,
            };
        }
        Ok(gone)
    }
}
