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
    status_check_rollup: Option<Rollup>,
}

impl BranchChecksRaw {
    /// Each check at the newest commit that it says something of; none where there is no such branch.
    pub(crate) fn last(self) -> Option<Vec<LastCheck>> {
        let mut last = IndexMap::new();
        for commit in self.branch?.target.history.nodes {
            for (name, outcome) in commit.ended() {
                last.entry(name.clone()).or_insert_with(|| LastCheck {
                    name,
                    outcome,
                    commit: commit.oid.clone(),
                });
            }
        }
        Some(last.into_values().collect())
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
