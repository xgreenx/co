//! `build/live.toml`: where the live systems stand.

use co_core::{Build, ConfigError, Repo};
use serde::Deserialize;

/// The file's name in the build folder.
const FILE: &str = "live.toml";

/// `build/live.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LiveToml {
    /// The session browser's place.
    pub session_browser: Place,
}

/// Where a service runs, where its image lies and what builds it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The kubectl context of its cluster.
    pub context: String,
    /// Its namespace.
    pub namespace: String,
    /// The ECR repository of its image.
    pub images: String,
    /// The AWS profile that reads the images.
    pub profile: String,
    /// Their AWS region.
    pub region: String,
    /// The GitHub repository that builds the image.
    pub repository: Repo,
}

impl LiveToml {
    /// The file in `build`.
    pub fn of(build: &Build) -> Result<LiveToml, ConfigError> {
        toml::from_str(&build.text(FILE)?).map_err(|source| ConfigError::Toml {
            name: FILE.to_owned(),
            source: Box::new(source),
        })
    }
}
