//! A pull request as the page links it.

use co_core::PullRequestRef;
use serde::{Deserialize, Serialize};

/// A pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrLink {
    /// The account its repository belongs to.
    pub owner: String,
    /// Its repository, without the account.
    pub repo: String,
    /// Its number.
    pub number: u64,
}

impl From<PullRequestRef> for PrLink {
    fn from(link: PullRequestRef) -> PrLink {
        PrLink {
            owner: link.repo.owner().to_owned(),
            repo: link.repo.name().to_owned(),
            number: link.number,
        }
    }
}
