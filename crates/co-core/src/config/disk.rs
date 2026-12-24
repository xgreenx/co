//! `disk.toml`: what may go from the machine's disk, because it can be built or fetched again.

use std::path::PathBuf;

use serde::Deserialize;

use crate::subject::Repo;

/// What may go. A folder named nowhere here stays. A path starts at the account's home.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskRules {
    /// The repositories whose clones' build folders may go.
    pub repos: Vec<Repo>,
    /// The folders that hold clones side by side, each clone's build folder at its own top.
    pub clones: Vec<PathBuf>,
    /// The build folders that stand in no clone.
    #[serde(default)]
    pub builds: Vec<PathBuf>,
    /// The folders of what was fetched.
    #[serde(default)]
    pub caches: Vec<Cache>,
    /// The repositories of Docker's images that may go, as Docker prints them: their registry holds each image too.
    #[serde(default)]
    pub images: Vec<String>,
    /// What stays, with everything in it and every folder above it.
    #[serde(default)]
    pub keep: Vec<PathBuf>,
}

/// A folder of what a program fetched and fetches again.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cache {
    /// Where it stands.
    pub path: PathBuf,
    /// The files the program locks while it works in it.
    #[serde(default)]
    pub locks: Vec<PathBuf>,
}
