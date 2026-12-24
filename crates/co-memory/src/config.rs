//! `build/memory.toml`: where a member's note goes.

use co_core::{Build, ConfigError};
use serde::Deserialize;

/// The table in the build folder.
pub const FILE: &str = "memory.toml";

/// `build/memory.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryToml {
    /// Whether `co hook write` refuses a write into a Claude project's memory folder. The file must say it: a slip in the
    /// key would switch the refusal off.
    only_way: bool,
}

impl MemoryToml {
    /// The table in `build`, read live: a hook in a product clone reads the main checkout's file.
    pub fn of(build: &Build) -> Result<MemoryToml, ConfigError> {
        toml::from_str(&build.text(FILE)?).map_err(|source| ConfigError::Toml {
            name: FILE.to_owned(),
            source: Box::new(source),
        })
    }

    /// Whether a new note goes through `co memory propose` alone, so a write into Claude Code's own memory folders is
    /// refused.
    pub fn only_way(&self) -> bool {
        self.only_way
    }
}
