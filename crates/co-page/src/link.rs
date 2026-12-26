//! A pull request as the page links it.

use co_core::{
    PullRequestRef,
    Refusal,
};
use serde::{
    Deserialize,
    Serialize,
};

/// A pull request.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PrLink {
    /// The account its repository belongs to.
    pub owner: String,
    /// Its repository, without the account.
    pub repo: String,
    /// Its number.
    pub number: u64,
}

impl PrLink {
    /// The pull request it links.
    pub(crate) fn request(&self) -> Result<PullRequestRef, Refusal> {
        let repo = format!("{}/{}", self.owner, self.repo)
            .parse()
            .map_err(Refusal::of)?;
        Ok(PullRequestRef {
            repo,
            number: self.number,
        })
    }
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
