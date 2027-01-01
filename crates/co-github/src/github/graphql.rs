//! What co asks GitHub's GraphQL API, a module for each question with its text and the answer it reads into. The
//! fragments go out for many PRs at once, one aliased `repository` per PR.

use std::collections::BTreeMap;

use co_core::Sha;
use serde::{
    Deserialize,
    de::{
        DeserializeOwned,
        IgnoredAny,
    },
};

use crate::github::reader::Reader;

mod activity;
mod author;
mod branch_checks;
mod carriers;
mod checks;
mod ends;
mod files;
mod head;
mod look;
mod merge_state;
mod merged;
mod merged_below;
mod newest;
mod open;
mod open_heads;
mod paths;
mod release;
mod repositories;
mod settled;
mod size;
mod squash;
mod state;
mod tips;
mod unstarted;

pub(crate) use activity::{
    ActivityRaw,
    CommentRaw,
    GitActor,
    Post,
};
pub(crate) use author::{
    Author,
    Named,
};
pub(crate) use branch_checks::{
    BRANCH_CHECKS,
    BranchChecksRaw,
};
pub(crate) use carriers::CarriersRaw;
pub(crate) use checks::ChecksRaw;
pub(crate) use ends::EndsRaw;
pub(crate) use files::FilesAt;
pub(crate) use head::HeadRaw;
pub(crate) use look::LookRaw;
pub(crate) use merge_state::MergeStateRaw;
pub(crate) use merged::{
    HistoryAt,
    MERGED,
};
pub(crate) use merged_below::MergedBelowRaw;
pub(crate) use newest::{
    NEWEST,
    NewestRaw,
};
pub(crate) use open::{
    OPEN,
    OpenRaw,
};
pub(crate) use open_heads::OpenHeadsRaw;
pub(crate) use paths::PathsRaw;
pub(crate) use release::{
    RELEASE,
    ReleaseAt,
};
pub(crate) use repositories::{
    OwnerRaw,
    REPOSITORIES,
};
pub(crate) use settled::SettledRaw;
pub(crate) use size::SizeRaw;
pub(crate) use squash::{
    SQUASH,
    SquashAt,
    Squashed,
};
pub(crate) use state::StateRaw;
pub(crate) use tips::{
    Newest,
    TipsRaw,
};
pub(crate) use unstarted::{
    NeverStarted,
    Unstarted,
};

/// A fragment on `PullRequest`, its text, and how many PRs one query asks it for: GitHub caps a query's cost.
pub(crate) trait Fragment: DeserializeOwned + Send {
    /// The fragment's name in `TEXT`.
    const NAME: &'static str;
    /// The fragment's definition.
    const TEXT: &'static str;
    /// PRs per query.
    const BATCH: usize;
    /// Who may read all of it.
    const READER: Reader = Reader::App;

    /// Whether the App sees here what the login `gh` holds would. GitHub names a member of an organization who shows
    /// the membership to nobody a contributor or a stranger to it, and says nothing of it.
    fn whole(&self) -> bool {
        true
    }
}

/// PRs per query that reads up to 200 comments and reviews each.
const PR_BATCH: usize = 25;

/// PRs per query that reads a few fields each.
const STATE_BATCH: usize = 100;

/// A connection's nodes.
#[derive(Debug, Deserialize)]
pub(crate) struct Nodes<T> {
    pub(crate) nodes: Vec<T>,
}

/// Where a connection's part ends.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    pub(crate) has_next_page: bool,
}

/// A connection's size.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Count {
    pub(crate) total_count: u64,
}

/// An object's id.
#[derive(Debug, Deserialize)]
pub(crate) struct Oid {
    pub(crate) oid: Sha,
}

/// A GraphQL answer's data, null where gh failed whole, and why any part of it is null.
#[derive(Debug, Deserialize)]
pub(crate) struct Answer<T> {
    pub(crate) data: Option<T>,
    #[serde(default = "Vec::new")]
    pub(crate) errors: Vec<Failure>,
}

/// Why a field of a GraphQL answer is null.
#[derive(Debug, Deserialize)]
pub(crate) struct Failure {
    #[serde(default)]
    pub(crate) message: String,
    /// What kind of failure it is, in GitHub's word.
    #[serde(default, rename = "type")]
    kind: String,
    /// The field, from the query's root down.
    #[serde(default)]
    path: Vec<Step>,
}

/// One step of a field's path: a name, or a place in a list.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Step {
    Field(String),
    Place(IgnoredAny),
}

impl Failure {
    /// Whether the login's limit is used up.
    pub(crate) fn limited(&self) -> bool {
        // GitHub writes both.
        matches!(self.kind.as_str(), "RATE_LIMITED" | "RATE_LIMIT")
    }

    /// Whether it is of a field inside the PR `alias` names, which GitHub did resolve. Whom a review is asked of does
    /// not count: a team the login may not see is no user either way.
    pub(crate) fn refuses_a_part_of(&self, alias: &str) -> bool {
        let named = |name: &str| {
            self.path
                .iter()
                .any(|step| matches!(step, Step::Field(field) if field == name))
        };
        self.path.len() > 2
            && matches!(self.path.first(), Some(Step::Field(first)) if first == alias)
            && !named("requestedReviewer")
    }
}

/// One aliased `repository` of a batch: its PR, null where GitHub cannot resolve it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepoNode<T> {
    pub(crate) pull_request: Option<T>,
}

/// A batch's answer: each alias's repository, null where GitHub cannot resolve it.
pub(crate) type Batch<T> = BTreeMap<String, Option<RepoNode<T>>>;

/// What a query reads of one repository, null where GitHub cannot resolve that.
#[derive(Debug, Deserialize)]
pub(crate) struct InRepository<T> {
    pub(crate) repository: Option<T>,
}
