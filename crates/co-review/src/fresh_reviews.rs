//! `fresh.toml`: after how many requests of others that a member judged its conversation ends.

use std::num::NonZeroU8;

use co_core::{
    Build,
    ConfigError,
    ForWhom,
};
use serde::Deserialize;
use thiserror::Error;

/// The settings' name in the build folder.
const FRESH: &str = "fresh.toml";

/// `fresh.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct FreshReviews {
    /// Whose.
    pub members: ForWhom,
    /// The number, between two reviews.
    pub after: NonZeroU8,
    /// The number from which a review still under way holds nothing back; no less than the other.
    pub latest: NonZeroU8,
}

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    #[serde(rename = "for")]
    members: ForWhom,
    after: NonZeroU8,
    latest: NonZeroU8,
}

/// Numbers of reviews of which the latest comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("`latest` is {latest}, less than `after`, {after}")]
struct LatestFirst {
    after: NonZeroU8,
    latest: NonZeroU8,
}

impl TryFrom<Written> for FreshReviews {
    type Error = LatestFirst;

    fn try_from(written: Written) -> Result<FreshReviews, LatestFirst> {
        let Written {
            members,
            after,
            latest,
        } = written;
        match latest < after {
            true => Err(LatestFirst { after, latest }),
            false => Ok(FreshReviews {
                members,
                after,
                latest,
            }),
        }
    }
}

impl FreshReviews {
    /// The rule of the company's settings; none where they hold no such file.
    pub fn of(build: &Build) -> Result<Option<FreshReviews>, ConfigError> {
        build.read_if_there(FRESH)
    }
}
