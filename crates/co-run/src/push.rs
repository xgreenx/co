//! What a run has to do with a push of its commit, and what the checks of a push came to.

use std::{
    collections::BTreeSet,
    fmt,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    PullRequestRef,
    Repo,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    entry::{
        End,
        Entry,
        Out,
        State,
    },
    lanes::Lane,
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

/// The open request whose branch a push joins commits into.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedInto {
    /// The request.
    pub request: PullRequestRef,
    /// How it has to stand as the push goes out.
    pub only: OnlyWhile,
}

/// How a request has to stand for a join to go into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnlyWhile {
    /// A draft: its author marked nothing ready yet.
    Draft,
    /// Open, and not about to merge.
    Unhurried,
    /// Open, though it merges within minutes.
    Open,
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

    /// The branch that it sets, the first of several; none where it sets none.
    pub fn branch(&self) -> Option<&str> {
        self.refs
            .iter()
            .find_map(|name| name.strip_prefix("refs/heads/"))
    }

    /// What it sets and `other` does not; none where `other` sets it all.
    pub fn beyond(&self, other: &Target) -> Option<Target> {
        let refs: BTreeSet<String> = self.refs.difference(&other.refs).cloned().collect();
        let remote = self.remote.clone();
        (!refs.is_empty()).then_some(Target { remote, refs })
    }
}

/// Its refs, a branch by its name alone.
impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (place, name) in self.refs.iter().enumerate() {
            f.write_str(if place == 0 { "" } else { ", " })?;
            f.write_str(name.strip_prefix("refs/heads/").unwrap_or(name))?;
        }
        Ok(())
    }
}

/// What lets a commit go to its remote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cleared {
    /// Each check passed.
    Passed,
    /// None of the checks had anything to run on it.
    Nothing,
    /// Nothing checked it, for this reason.
    Unchecked(String),
}

/// What kept a push from sending its commit before git was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unsent {
    /// A check failed, or one did not start.
    Checks,
    /// The lints alone refuse what it brings.
    Lints,
    /// The request that it joins commits into took them no more, or did not read: what its member reads of that.
    Request(String),
}

/// Since when the other machine takes none of some runs.
#[derive(Debug, Default)]
pub struct Silence {
    /// The first look that found one of them refused since it took the last.
    since: Option<Instant>,
    /// When its work on the last of them ended.
    taken: Option<At>,
}

impl Silence {
    /// How long it lasts at `now`, as `runs` stand then, those that ended included; nothing while one of them runs or none was
    /// refused. A run that only asks that machine again ends no silence: one that it took does.
    pub fn lasts(&mut self, runs: &[Seen], now: Instant) -> Duration {
        let taken = runs.iter().filter_map(Seen::left_there).max();
        if taken > self.taken {
            *self = Silence { since: None, taken };
        }
        let mut open = runs.iter().filter(|seen| seen.state.open());
        let is_running = open.clone().any(|seen| seen.state == State::Running);
        if is_running || !open.any(|seen| seen.entry.shut.is_some()) {
            return Duration::ZERO;
        }
        now.duration_since(*self.since.get_or_insert(now))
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

impl Seen {
    /// When the other machine's work on it ended, by its end or by that machine's loss; none where that took none of it.
    fn left_there(&self) -> Option<At> {
        let Entry {
            what,
            ended,
            shut,
            losses,
            ..
        } = &self.entry;
        let has_end = matches!(self.state, State::Ended(End::Passed | End::Failed(_)));
        let was_there = what.lane == Lane::Away && (has_end || *losses > 0);
        let lost = || shut.as_ref().map(|shut| shut.at);
        was_there.then(|| ended.or_else(lost)).flatten()
    }

    /// What kept its push from the remote, in words; none for a run that sent its commit or is no push. `checks` gives the
    /// checks of the push with a number.
    pub fn kept_back<E>(
        &self,
        checks: impl FnOnce(u64) -> Result<Vec<Entry>, E>,
    ) -> Result<Option<String>, E> {
        let entry = &self.entry;
        if entry.target().is_none() || self.state != State::Ended(End::Failed(None)) {
            return Ok(None);
        }
        if entry.cleared.is_some() {
            return Ok(Some("refused by git or a rule after its checks".to_owned()));
        }
        match &entry.unsent {
            Some(Unsent::Lints) => return Ok(Some("refused by the lints".to_owned())),
            Some(Unsent::Request(why)) => {
                return Ok(Some(format!("refused after its checks ({why})")));
            }
            // A run whose process died wrote nothing down: its checks tell.
            Some(Unsent::Checks) | None => {}
        }
        let failed: Vec<String> = checks(entry.id)?
            .iter()
            .filter(|check| check.end.as_ref() != Some(&End::Passed))
            .map(|check| format!("`{}`, run {}", check.what.said(), check.id))
            .collect();
        Ok(Some(match failed.is_empty() {
            true => "refused, since a check did not start".to_owned(),
            false => format!("refused by {}", failed.join(" and ")),
        }))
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
        // One that goes on counts whatever clock its commit was made by.
        let open = self.unsettled()?.into_iter().rev().map(|seen| seen.entry);
        let newest = self.newest()?.take_while(|entry| entry.added >= since);
        Ok(open.chain(newest).find_map(|entry| {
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
            Cleared::Nothing => format!(
                "no check had anything to run on this commit before its push, in run {}\n",
                push.id
            ),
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

    /// The runs that still have a commit checked for a push to `branch` of `repo`.
    pub fn pushing_to(&self, repo: &Repo, branch: &str) -> Result<Vec<Seen>, RunsError> {
        let name = format!("refs/heads/{branch}");
        let mut open = self.unsettled()?;
        open.retain(|seen| {
            seen.state.open()
                && seen.entry.what.repo.as_ref() == Some(repo)
                && seen
                    .entry
                    .target()
                    .is_some_and(|target| target.refs.contains(&name))
        });
        Ok(open)
    }

    /// The runs that still have a commit checked for a push that sets a ref of `target`.
    pub fn pushing(&self, target: &Target) -> Result<Vec<Seen>, RunsError> {
        let mut open = self.unsettled()?;
        open.retain(|seen| {
            seen.state.open() && seen.entry.target().is_some_and(|own| own.meets(target))
        });
        Ok(open)
    }

    /// What is read of the end of a push whose run, over as `seen`, said nothing of it itself: the commit may have gone once
    /// the run began to send it.
    pub fn unsaid(&self, seen: &Seen) -> String {
        let id = seen.entry.id;
        let what = match seen.entry.cleared {
            None => format!("**Nothing was pushed:** its run {id} {}", seen.state),
            Some(_) => format!(
                "**Your push may not have gone:** its run {id} {}, after the checks, while it pushed",
                seen.state
            ),
        };
        let log = self.log(id);
        format!("{what}. `git push` again; its output: {}", log.display())
    }

    /// The checks of the push that run `push` makes which are not over.
    pub fn checking(&self, push: u64) -> Result<Vec<Seen>, RunsError> {
        let mut open = self.only(push, |_| true)?;
        open.retain(|seen| seen.state.open() && seen.entry.check_of() == Some(push));
        Ok(open)
    }

    /// Takes run `id` out, with each check that it waits for where it is a push. False when something they started goes on.
    pub fn take_out_whole(&self, id: u64, out: &Out) -> Result<bool, RunsError> {
        let gone = self.take_out(id, out, GRACE)?;
        Ok(self.take_checks_out(id, out)? && gone)
    }

    /// Takes run `id` out with its checks, as [`Runs::take_out_whole`] does. False where it was over before.
    pub fn take_out_open(&self, id: u64, out: &Out) -> Result<bool, RunsError> {
        let was_open = match self.take_out(id, out, GRACE) {
            Err(RunsError::Over { .. }) => false,
            taken => taken.map(|_| true)?,
        };
        self.take_checks_out(id, out)?;
        Ok(was_open)
    }

    /// Takes each check out that run `id` waits for. False when something they started goes on.
    fn take_checks_out(&self, id: u64, out: &Out) -> Result<bool, RunsError> {
        let mut gone = true;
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
