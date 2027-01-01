//! How the checks of a branch last ended.

use std::collections::BTreeMap;

use co_core::Sha;
use indexmap::IndexMap;
use serde::Deserialize;

use crate::github::{
    graphql::{
        Nodes,
        checks::Rollup,
    },
    pull_request::{
        BranchChecks,
        Cut,
        LastCheck,
        Outcome,
    },
};

/// The checks of the newest commits of a branch.
pub(crate) const BRANCH_CHECKS: &str =
    include_str!("../../../graphql/branch_checks.graphql");

/// What [`BRANCH_CHECKS`] reads of a repository; no `ref` where it has no such branch.
#[derive(Debug, Deserialize)]
pub(crate) struct BranchChecksRaw {
    #[serde(rename = "ref")]
    branch: Option<BranchRaw>,
}

#[derive(Debug, Deserialize)]
struct BranchRaw {
    target: TipRaw,
}

#[derive(Debug, Deserialize)]
struct TipRaw {
    history: Nodes<CommitRaw>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitRaw {
    oid: Sha,
    parents: Nodes<Parent>,
    status_check_rollup: Option<Rollup>,
}

#[derive(Debug, Deserialize)]
struct Parent {
    oid: Sha,
}

impl BranchChecksRaw {
    /// Each check at the newest commit of the branch that it says something of; none where there is no such branch. The
    /// commits that a merge brought in are passed over: their checks are those of a request.
    pub(crate) fn last(self) -> Option<BranchChecks> {
        let read = self.branch?.target.history.nodes;
        let mut next = read.first().map(|tip| tip.oid.clone());
        let mut read: BTreeMap<_, _> = read
            .into_iter()
            .map(|commit| (commit.oid.clone(), commit))
            .collect();
        let (mut last, mut cut, mut before) = (IndexMap::new(), None, None);
        while let Some(one) = next.take() {
            let Some(commit) = read.remove(&one) else {
                // A branch without merges is read as far as was asked for.
                cut = before.filter(|_| !read.is_empty()).map(Cut::Commits);
                break;
            };
            if commit
                .status_check_rollup
                .as_ref()
                .is_some_and(Rollup::is_cut)
            {
                cut = Some(Cut::Checks(commit.oid));
                break;
            }
            for (name, outcome) in commit.ended() {
                last.entry(name.clone()).or_insert_with(|| LastCheck {
                    name,
                    outcome,
                    commit: commit.oid.clone(),
                });
            }
            next = commit.parents.nodes.into_iter().next().map(|one| one.oid);
            before = Some(commit.oid);
        }
        Some(BranchChecks {
            last: last.into_values().collect(),
            cut,
        })
    }
}

impl CommitRaw {
    /// How each check ended there. Of several with one name, one that failed counts; a cancelled one says nothing.
    fn ended(&self) -> BTreeMap<String, Outcome> {
        let newest = self.status_check_rollup.iter().flat_map(Rollup::newest);
        let mut ended = BTreeMap::new();
        for context in newest.filter(|context| !context.cancelled()) {
            let Some(outcome) = context.outcome() else {
                continue;
            };
            let held = ended.entry(context.name().to_owned()).or_insert(outcome);
            if outcome == Outcome::Failed {
                *held = outcome;
            }
        }
        ended
    }
}
