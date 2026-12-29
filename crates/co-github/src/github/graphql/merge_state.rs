//! Whether a PR merges now, and how.

use std::num::ParseIntError;

use co_core::{
    PrState,
    PullRequestRef,
    Sha,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::github::{
    graphql::{
        Fragment,
        Nodes,
        author::Author,
    },
    pull_request::{
        Association,
        GitHubReview,
        MergeMethods,
        MergeState,
        MergedAs,
    },
    stamp::Stamp,
    state::{
        MergeStatus,
        ReviewDecision,
        ReviewState,
    },
};

/// PRs per query that has GitHub work out for each whether it merges and rebases, which takes the time: small ones,
/// asked together, answer sooner.
pub(crate) const MERGE_BATCH: usize = 5;

/// One PR of `merge_state.graphql`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MergeStateRaw {
    pub(crate) merge_state_status: MergeStatus,
    pub(crate) review_decision: Option<ReviewDecision>,
    pub(crate) can_be_rebased: bool,
    pub(crate) state: PrState,
    pub(crate) base_ref_name: String,
    /// None once the branch is deleted.
    base_ref: Option<Heading>,
    /// None while nobody set it to merge by itself.
    pub(crate) auto_merge_request: Option<IgnoredAny>,
    /// None while it is not merged.
    merged_at: Option<Stamp>,
    merge_commit: Option<MergeCommit>,
    opinions: Nodes<Opinion>,
    pub(crate) base_repository: BaseRepository,
}

impl MergeStateRaw {
    /// The open PR this one is stacked on: the one whose head is its base branch, where that is not the repository's
    /// default branch. A fork's branch of that name heads another PR.
    pub(crate) fn stacked_on(&self) -> Option<PullRequestRef> {
        if self.state != PrState::Open || self.based_on_default() {
            return None;
        }
        let headed = &self.base_ref.as_ref()?.prs.nodes;
        headed
            .iter()
            .find(|pr| !pr.is_cross_repository)
            .map(|pr| pr.url.clone())
    }

    /// Whether its base is the repository's default branch.
    pub(crate) fn based_on_default(&self) -> bool {
        self.base_ref_name == self.base_repository.default_branch_ref.name
    }
}

/// A number that GraphQL writes as text.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
struct BigInt(u64);

impl TryFrom<String> for BigInt {
    type Error = ParseIntError;

    fn try_from(text: String) -> Result<BigInt, ParseIntError> {
        text.parse().map(BigInt)
    }
}

/// A review, as far as it says who asks for changes.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Opinion {
    full_database_id: BigInt,
    state: ReviewState,
    author: Option<Author>,
    author_association: Association,
    submitted_at: Option<Stamp>,
    body: String,
}

impl From<Opinion> for GitHubReview {
    fn from(opinion: Opinion) -> Self {
        let author = opinion.author.unwrap_or_else(Author::ghost);
        Self {
            commit: None,
            body: opinion.body,
            state: opinion.state,
            bot: author.bot(),
            association: opinion.author_association,
            author: author.login.to_string(),
            id: opinion.full_database_id.0,
            at: opinion.submitted_at.map(|stamp| stamp.0),
        }
    }
}

/// The commit that a merge made.
#[derive(Debug, Deserialize)]
struct MergeCommit {
    oid: Sha,
}

/// A branch, with the open PRs it heads.
#[derive(Debug, Deserialize)]
struct Heading {
    #[serde(rename = "associatedPullRequests")]
    prs: Nodes<Headed>,
}

/// One PR a branch heads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Headed {
    url: PullRequestRef,
    is_cross_repository: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BaseRepository {
    pub(crate) default_branch_ref: BranchRef,
    rebase_merge_allowed: bool,
    merge_commit_allowed: bool,
    squash_merge_allowed: bool,
}

impl From<&BaseRepository> for MergeMethods {
    fn from(repository: &BaseRepository) -> Self {
        Self {
            rebase: repository.rebase_merge_allowed,
            merge: repository.merge_commit_allowed,
            squash: repository.squash_merge_allowed,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct BranchRef {
    pub(crate) name: String,
}

impl From<MergeStateRaw> for MergeState {
    fn from(raw: MergeStateRaw) -> Self {
        let stacked_on = raw.stacked_on();
        let opinions = raw.opinions.nodes.into_iter();
        let reviews: Vec<GitHubReview> = opinions.map(GitHubReview::from).collect();
        let vetoers = GitHubReview::vetoers(&reviews);
        Self {
            vetoers: vetoers.into_iter().map(str::to_owned).collect(),
            stacked_on,
            base: raw.base_ref_name,
            methods: MergeMethods::from(&raw.base_repository),
            default_branch: raw.base_repository.default_branch_ref.name,
            status: raw.merge_state_status,
            decision: raw.review_decision,
            rebaseable: raw.can_be_rebased,
            state: raw.state,
            by_itself: raw.auto_merge_request.is_some(),
            landed: raw
                .merged_at
                .zip(raw.merge_commit)
                .map(|(Stamp(at), commit)| MergedAs {
                    at,
                    commit: commit.oid,
                }),
        }
    }
}

impl Fragment for MergeStateRaw {
    const NAME: &'static str = "MergeState";
    const TEXT: &'static str = include_str!("../../../graphql/merge_state.graphql");
    const BATCH: usize = MERGE_BATCH;
}
