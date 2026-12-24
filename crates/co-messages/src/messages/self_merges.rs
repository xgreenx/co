//! The merges the daemon started by itself, as the log holds them: what each was started on, and how it ended.

use co_core::{PullRequestRef, Repo, Sha};
use co_github::Act;

use crate::messages::record::{SelfMergeEnded, SelfMergeStarted};

/// One merge the daemon started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartedMerge {
    /// Its start.
    pub start: SelfMergeStarted,
    /// How it ended; none while nobody knows, as after a stop of the daemon in the middle.
    pub ended: Option<SelfMergeEnded>,
}

/// Those of the whole log, in the order started.
#[derive(Debug, Default)]
pub(crate) struct SelfMerges(Vec<StartedMerge>);

impl SelfMerges {
    pub(crate) fn started(&mut self, start: &SelfMergeStarted) {
        self.0.push(StartedMerge {
            start: start.clone(),
            ended: None,
        });
    }

    /// `ended` is of the last one started on its pull request.
    pub(crate) fn ended(&mut self, ended: &SelfMergeEnded) {
        let last = self.0.iter_mut().rfind(|merge| merge.start.pr() == Some(&ended.pr));
        if let Some(last) = last {
            last.ended = Some(ended.clone());
        }
    }

    pub(crate) fn open(&self) -> impl Iterator<Item = &StartedMerge> {
        self.0.iter().filter(|merge| merge.ended.is_none())
    }

    /// Whether one was ever started on `pr` at `head`.
    pub(crate) fn was_started(&self, pr: &PullRequestRef, head: &Sha) -> bool {
        self.0
            .iter()
            .any(|merge| merge.start.pr() == Some(pr) && merge.start.act.head() == head)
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
