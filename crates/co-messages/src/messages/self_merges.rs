//! The merges the daemon started by itself, as the log holds them: what each was started on, and how it ended.

use std::fmt;

use co_core::{
    At,
    PullRequestRef,
    Repo,
    Sha,
};
use co_github::{
    Act,
    Seen,
};
use co_store::called::called;
use jiff::{
    Timestamp,
    civil::Date,
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::messages::record::{
    Merged,
    SelfMergeEnded,
    SelfMergeStarted,
};

/// One merge the daemon started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedMerge {
    /// Its start.
    pub start: SelfMergeStarted,
    /// How it ended; none while nobody knows, as after a stop of the daemon in the middle.
    pub ended: Option<SelfMergeEnded>,
    /// The commit it made on its base; none until the pull request's merge at its head is logged.
    pub commit: Option<String>,
}

impl StartedMerge {
    /// The UTC day it started.
    pub fn day(&self) -> Date {
        Timestamp::from(self.start.at)
            .to_zoned(TimeZone::UTC)
            .date()
    }

    /// Whether it merged: GitHub showed it done, or its commit came after an end that nobody could tell.
    pub fn is_merged(&self) -> bool {
        match self.ended.as_ref().map(|ended| &ended.seen) {
            Some(Seen::Done { .. }) => true,
            Some(Seen::NotDone { .. }) => false,
            Some(Seen::Unknown { .. } | Seen::Runs { .. } | Seen::Waits { .. })
            | None => self.commit.is_some(),
        }
    }

    fn goes_again(&self) -> bool {
        self.ended.as_ref().is_some_and(|ended| ended.again)
    }

    /// Whose login GitHub showed for it.
    pub fn by(&self) -> Option<&str> {
        match &self.ended.as_ref()?.seen {
            Seen::Done { by, .. } => by.as_deref(),
            _ => None,
        }
    }
}

impl fmt::Display for StartedMerge {
    /// The pull request, its head, how it ended, the commit it made, whose account GitHub shows and whose approves
    /// counted.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let StartedMerge {
            start,
            ended,
            commit,
        } = self;
        if let Some(pr) = start.pr() {
            write!(f, "{pr} at {}: ", start.act.head())?;
        }
        match ended.as_ref().map(|ended| &ended.seen) {
            _ if self.is_merged() => {
                f.write_str("merged")?;
                if let Some(commit) = commit {
                    write!(f, " as {commit}")?;
                }
                if let Some(by) = self.by() {
                    write!(f, " by {by}")?;
                }
            }
            Some(Seen::NotDone { why }) => write!(f, "not merged ({})", why.trim_end())?,
            Some(Seen::Unknown { why, .. }) => {
                write!(f, "nobody can tell ({})", why.trim_end())?
            }
            Some(Seen::Done { .. } | Seen::Runs { .. } | Seen::Waits { .. }) | None => {
                f.write_str("started, its end is not known yet")?;
            }
        }
        let approved: Vec<String> = start
            .approved
            .iter()
            .map(|name| called(name).to_string())
            .collect();
        write!(f, "; approved by {}", approved.join(", "))
    }
}

/// Those of the whole log, in the order started.
#[derive(Debug, Default)]
pub(crate) struct SelfMerges(Vec<StartedMerge>);

impl SelfMerges {
    pub(crate) fn started(&mut self, start: &SelfMergeStarted) {
        self.0.push(StartedMerge {
            start: start.clone(),
            ended: None,
            commit: None,
        });
    }

    /// `ended` is of the last one started on its pull request.
    pub(crate) fn ended(&mut self, ended: &SelfMergeEnded) {
        let last = self
            .0
            .iter_mut()
            .rfind(|merge| merge.start.pr() == Some(&ended.pr));
        if let Some(last) = last {
            last.ended = Some(ended.clone());
        }
    }

    /// The pull request of `merged` merged, whoever did it.
    pub(crate) fn merged(&mut self, merged: &Merged) {
        let last = self
            .0
            .iter_mut()
            .rfind(|merge| merge.start.pr() == Some(&merged.pr));
        if let Some(last) =
            last.filter(|last| last.start.act.head().as_str() == merged.head)
        {
            last.commit = Some(merged.commit.clone());
        }
    }

    /// Those started on the UTC day `day` or later.
    pub(crate) fn since(
        &self,
        day: Date,
    ) -> impl DoubleEndedIterator<Item = &StartedMerge> {
        self.0.iter().filter(move |merge| merge.day() >= day)
    }

    pub(crate) fn open(&self) -> impl Iterator<Item = &StartedMerge> {
        self.0.iter().filter(|merge| merge.ended.is_none())
    }

    fn at<'m>(
        &'m self,
        pr: &'m PullRequestRef,
        head: &'m Sha,
    ) -> impl Iterator<Item = &'m StartedMerge> {
        let at = move |merge: &&StartedMerge| {
            merge.start.pr() == Some(pr) && merge.start.act.head() == head
        };
        self.0.iter().filter(at)
    }

    /// Whether one was started on `pr` at `head` that may not start once more.
    pub(crate) fn was_started(&self, pr: &PullRequestRef, head: &Sha) -> bool {
        self.at(pr, head).any(|merge| !merge.goes_again())
    }

    /// When the one on `pr` at `head` ended that was refused and may start once more.
    pub(crate) fn refused_at(&self, pr: &PullRequestRef, head: &Sha) -> Option<At> {
        let ended = self.at(pr, head).filter_map(|merge| merge.ended.as_ref());
        ended
            .filter(|ended| ended.again)
            .map(|ended| ended.at)
            .last()
    }

    /// Whether one in `repo` has not ended.
    pub(crate) fn runs_in(&self, repo: &Repo) -> bool {
        self.open().any(|merge| merge.start.act.repo() == repo)
    }
}

impl SelfMergeStarted {
    /// The pull request it merges.
    pub fn pr(&self) -> Option<&PullRequestRef> {
        Act::pr(&self.act)
    }
}
