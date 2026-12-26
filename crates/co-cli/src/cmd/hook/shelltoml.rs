//! `build/shell.toml`: the labels of a member's containers, and the lock of its commands.

use std::path::{
    Path,
    PathBuf,
};

use co_command::lock::Lock;
use co_core::{
    Build,
    ConfigError,
};
use co_docker::Labels;
use serde::Deserialize;

/// The table in the build folder.
pub const FILE: &str = "shell.toml";

/// `build/shell.toml`: the labels of a member's containers, and the lock of its commands. Without the file there is none of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellToml {
    /// The labels of a member's containers; without them none gets one.
    #[serde(default)]
    pub(crate) container: Option<Labels>,
    /// The lock of macOS that a member's commands start under; without it none does.
    #[serde(default)]
    pub(crate) lock: Option<Lock>,
}

impl ShellToml {
    /// The table in `build`, read live, so a change holds from the next command on.
    pub fn of(build: &Build) -> Result<ShellToml, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// What a duty of the daemon follows for the table in the folder `build`: the file, or the folder until it is there.
    pub(crate) fn followed(build: &Path) -> PathBuf {
        let table = build.join(FILE);
        match table.exists() {
            true => table,
            false => build.to_owned(),
        }
    }
}
