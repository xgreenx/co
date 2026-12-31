//! What keeps a pull request from merging: the holds members set on it, and whether complete merge lines merge by
//! themselves.

use std::{
    collections::HashMap,
    iter,
};

use co_core::{
    At,
    PullRequestRef,
    Repo,
};
use co_store::roster::Directory;

use super::{
    mailroom::Mailroom,
    record::{
        PrHold,
        PrUnhold,
        Record,
        SelfMergeOff,
        Switch,
    },
};
use crate::queue::SelfMergeSwitch;

/// A switch of whether complete merge lines merge by themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfMergeSwitched {
    /// Which way.
    pub to: SelfMergeSwitch,
    /// By whom and when.
    pub switch: Switch,
    /// The pull request whose merge ended otherwise than the watcher started it; none for anybody's word.
    pub pr: Option<PullRequestRef>,
}

/// The holds and the switch, as the log folds to them.
#[derive(Debug, Default)]
pub(crate) struct Stops {
    /// The holds that stand, by their pull request.
    holds: HashMap<PullRequestRef, Vec<PrHold>>,
    /// When the last hold of each pull request that stood for a finding ended.
    ended: HashMap<PullRequestRef, At>,
    /// The last switch of whether merge lines merge by themselves.
    self_merge: Option<SelfMergeSwitched>,
}

impl Stops {
    /// Folds a hold, its end or a switch in; any other record changes nothing here.
    pub(crate) fn add(&mut self, record: &Record) {
        match record {
            Record::SelfMergeOn(switch) => {
                self.self_merge = Some(SelfMergeSwitched {
                    to: SelfMergeSwitch::On,
                    switch: switch.clone(),
                    pr: None,
                })
            }
            Record::SelfMergeOff(SelfMergeOff { by, at, pr }) => {
                self.self_merge = Some(SelfMergeSwitched {
                    to: SelfMergeSwitch::Off,
                    switch: Switch {
                        by: by.clone(),
                        at: *at,
                    },
                    pr: pr.clone(),
                })
            }
            Record::PrHeld(hold) => {
                let holds = self.holds.entry(hold.pr.clone()).or_default();
                holds.retain(|held| (&held.by, &held.finder) != (&hold.by, &hold.finder));
                holds.push(hold.clone());
            }
            Record::PrUnheld(PrUnhold {
                pr,
                holder,
                finder,
                at,
                ..
            }) => {
                if finder.is_some() {
                    self.ended.insert(pr.clone(), *at);
                }
                if let Some(holds) = self.holds.get_mut(pr) {
                    holds.retain(|held| (&held.by, &held.finder) != (holder, finder));
                }
            }
            _ => {}
        }
    }

    /// Passes over a line of a kind this co does not know: nothing merges by itself after it.
    pub(crate) fn skipped(&mut self) {
        self.self_merge = None;
    }
}

impl Mailroom {
    /// The holds that stand on `pr`, in the order set: of each member its own, and one for each other whose finding it
    /// holds it for.
    pub fn pr_holds(&self, pr: &PullRequestRef) -> &[PrHold] {
        self.stops()
            .holds
            .get(pr)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The hold that stops the reviews of `pr`: one that stands for a finding. Any other stops the merge alone.
    pub fn review_hold(&self, pr: &PullRequestRef) -> Option<&PrHold> {
        self.pr_holds(pr).iter().find(|hold| hold.finder.is_some())
    }

    /// When the last hold that stopped the reviews of `pr` ended; none where none did.
    pub fn reviews_let_go(&self, pr: &PullRequestRef) -> Option<At> {
        self.stops().ended.get(pr).copied()
    }

    /// The pull requests that `member`, by its session, keeps from merging, each with why, in their order.
    pub(crate) fn holds_of(&self, member: &str) -> Vec<(PullRequestRef, String)> {
        let holds = self
            .stops()
            .holds
            .values()
            .flatten()
            .filter(|hold| hold.by == member);
        let mut holds: Vec<_> = holds
            .map(|hold| (hold.pr.clone(), hold.reason.clone()))
            .collect();
        holds.sort();
        holds
    }

    /// The holds that stand on the pull requests of `repo`, by pull request, each one's in the order set.
    pub fn repo_holds(&self, repo: &Repo) -> Vec<PrHold> {
        let mut holds: Vec<_> = self
            .stops()
            .holds
            .iter()
            .filter(|(pr, _)| pr.repo == *repo)
            .collect();
        holds.sort_by_key(|(pr, _)| pr.number);
        holds
            .into_iter()
            .flat_map(|(_, holds)| holds.clone())
            .collect()
    }

    /// Every hold that stands, the oldest first.
    pub fn holds_by_age(&self) -> Vec<&PrHold> {
        let mut holds: Vec<_> = self.stops().holds.values().flatten().collect();
        holds.sort_by_key(|hold| (hold.at, hold.pr.number));
        holds
    }

    /// Whether a hold stands on any pull request.
    pub fn holds_any(&self) -> bool {
        self.stops().holds.values().any(|holds| !holds.is_empty())
    }

    /// The switch that lets merge lines merge by themselves, while it stands. Off without one, and from a line of a
    /// kind this co does not know on, which may be a stop.
    pub fn self_merge(&self) -> Option<&Switch> {
        self.last_self_merge()
            .filter(|last| last.to == SelfMergeSwitch::On)
            .map(|last| &last.switch)
    }

    /// The last switch of that, whichever way it went; none before the first, and from a line of a kind this co does not
    /// know on.
    pub fn last_self_merge(&self) -> Option<&SelfMergeSwitched> {
        self.stops().self_merge.as_ref()
    }

    /// The records by which `switch` turns merging by itself `to`: none where it stands so already. An off tells the
    /// managers in `staff` of the lines left to them, and stands without that where no staff reads or no manager is on
    /// it.
    pub(crate) fn self_merge_to(
        &self,
        to: SelfMergeSwitch,
        switch: Switch,
        staff: Option<&Directory>,
    ) -> Vec<Record> {
        match (to, self.self_merge()) {
            (SelfMergeSwitch::On, None) => vec![Record::SelfMergeOn(switch)],
            (SelfMergeSwitch::Off, Some(_)) => {
                let Switch { by, at } = switch;
                let told = staff.and_then(|staff| self.told_at_off(&by, at, staff));
                let off = Record::SelfMergeOff(SelfMergeOff { by, at, pr: None });
                iter::once(off).chain(told).collect()
            }
            (SelfMergeSwitch::On, Some(_)) | (SelfMergeSwitch::Off, None) => Vec::new(),
        }
    }
}
