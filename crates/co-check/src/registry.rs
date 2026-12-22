//! An ECR repository, read with `aws ecr describe-images`.

use co_core::CommandRunner;
use jiff::Timestamp;
use serde::Deserialize;

use crate::json::Json;
use crate::report::Unread;

/// An ECR repository, as a profile of the AWS CLI reads it.
pub(crate) struct ImageRepository<'a> {
    /// What runs `aws`.
    pub(crate) runner: &'a dyn CommandRunner,
    /// Its name.
    pub(crate) name: &'a str,
    /// The profile.
    pub(crate) profile: &'a str,
    /// Its region.
    pub(crate) region: &'a str,
}

impl ImageRepository<'_> {
    /// The tagged images, the newest push last. `BatchGetImage` would count as a pull, and a pull keeps an image from
    /// expiring.
    pub(crate) fn images(&self) -> Result<Vec<Image>, Unread> {
        let Self {
            name, profile, region, ..
        } = *self;
        let mut images = self
            .runner
            .json::<Images>(&[
                "aws",
                "ecr",
                "describe-images",
                "--profile",
                profile,
                "--region",
                region,
                "--repository-name",
                name,
                "--filter",
                "tagStatus=TAGGED",
                "--output",
                "json",
            ])?
            .image_details;
        images.sort_by_key(|image| image.pushed);
        Ok(images)
    }
}

/// What `aws ecr describe-images` prints.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Images {
    image_details: Vec<Image>,
}

/// An image of the repository.
#[derive(Deserialize)]
pub(crate) struct Image {
    #[serde(rename = "imageDigest")]
    pub(crate) digest: String,
    #[serde(rename = "imageTags")]
    pub(crate) tags: Vec<String>,
    #[serde(rename = "imagePushedAt")]
    pub(crate) pushed: Timestamp,
}
