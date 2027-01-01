//! A pull request as the page links it, and how much it changes.

use co_core::{
    PullRequestRef,
    Refusal,
};
use co_github::Size;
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

/// A pull request that is merged or asked about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizedPr {
    /// It.
    #[serde(flatten)]
    pub pr: PrLink,
    /// How much it changes; none where GitHub has not told it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Size>,
}

/// How much pull requests change, as GitHub last told it.
pub trait Sizes: Send + Sync {
    /// How much `pr` changes at the head that GitHub last told of; none where it told of none. GitHub is not asked.
    fn size(&self, pr: &PullRequestRef) -> Option<Size>;
}

impl SizedPr {
    /// `pr` with what `sizes` knows of it.
    pub(crate) fn of(pr: PullRequestRef, sizes: &dyn Sizes) -> SizedPr {
        SizedPr {
            size: sizes.size(&pr),
            pr: pr.into(),
        }
    }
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
