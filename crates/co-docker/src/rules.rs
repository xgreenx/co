//! `docker.toml`: the virtual machine Docker runs in, what it may take of the computer and for how long.

use std::{
    fmt,
    num::NonZeroU32,
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
};
use jiff::SignedDuration;
use serde::{
    Deserialize,
    Serialize,
};

/// The file's name in the build folder.
const FILE: &str = "docker.toml";

/// What the machine takes and how long one may hold it. A path starts at the account's home.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerRules {
    /// The processor cores it gets.
    pub cores: NonZeroU32,
    /// The memory it gets, in GiB.
    pub memory_gib: NonZeroU32,
    /// The folders its containers may see; none where the file lists none.
    #[serde(default)]
    pub mounts: Vec<Mount>,
    /// How long one hold lasts at most, such as `30m`, and how long one lasts that names no time.
    pub longest: SignedDuration,
    /// How long before a hold ends its holder is reminded.
    pub remind: SignedDuration,
    /// How long the machine stays on without a hold.
    pub grace: SignedDuration,
}

impl DockerRules {
    /// The rules in `build`; none without the file, and then co neither starts nor stops a machine.
    pub fn of(build: &Build) -> Result<Option<DockerRules>, ConfigError> {
        build.read_if_there(FILE)
    }
}

/// A folder the machine sees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    /// Where it stands.
    pub path: MountPath,
    /// Whether a container may write to it.
    #[serde(default)]
    pub writable: bool,
}

impl fmt::Display for Mount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "~/{}", self.path.as_path().display())?;
        match self.writable {
            true => Ok(()),
            false => f.write_str(" (read only)"),
        }
    }
}

/// A folder below the account's home, never the home itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PathBuf")]
pub struct MountPath(PathBuf);

impl MountPath {
    /// Its path from the home on.
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// Why a folder is not one the machine may see.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MountError {
    /// It is the home itself, or stands outside it.
    #[error("{0:?} is no folder below the home, written from the home on")]
    Place(PathBuf),
    /// Its name holds a `:` or a `,`, which end a path where the machine is started.
    #[error("{0:?} holds a `:` or a `,`")]
    Sign(PathBuf),
}

impl TryFrom<PathBuf> for MountPath {
    type Error = MountError;

    fn try_from(path: PathBuf) -> Result<MountPath, MountError> {
        let below = path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !below || path.components().next().is_none() {
            return Err(MountError::Place(path));
        }
        match path.to_str() {
            Some(text) if !text.contains([':', ',']) => Ok(MountPath(path)),
            _ => Err(MountError::Sign(path)),
        }
    }
}
