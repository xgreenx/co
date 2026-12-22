//! `build/harness.toml`: each harness member's work folder, the skills a member gets, each vendor's CLI, and the fact
//! store a summon's memories come from.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use co_core::{Build, ConfigError as BuildError, MemberName};
use serde::Deserialize;
use thiserror::Error;

use crate::{Install, Vendor};

/// The harness config's file in the build folder.
pub const FILE: &str = "harness.toml";

/// `build/harness.toml`, the tables a launcher reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct HarnessToml {
    /// Each harness member's row, by name.
    #[serde(default)]
    member: BTreeMap<String, MemberRow>,
    /// What every launcher shares.
    #[serde(default)]
    launcher: LauncherTable,
}

/// A harness member's row, `[member.<name>]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MemberRow {
    /// The member's work folder, under the home.
    pub work: PathBuf,
    /// Whether its launcher runs a postgres for it.
    #[serde(default)]
    pub postgres: bool,
}

/// `[launcher]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct LauncherTable {
    /// The skills each member gets, by their folder under `~/.claude/skills`.
    #[serde(default)]
    skills: Vec<String>,
    /// Each vendor's CLI, `[launcher.adapter.<vendor>]`.
    #[serde(default)]
    adapter: BTreeMap<Vendor, AdapterRow>,
}

/// `[launcher.adapter.<vendor>]`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct AdapterRow {
    /// The CLI's executable, under the home.
    executable: PathBuf,
    /// The model id it runs.
    model: String,
}

/// Why `build/harness.toml` gives a launcher no member or CLI.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The file did not read or parse.
    #[error(transparent)]
    Build(#[from] BuildError),
    /// No row names the member.
    #[error("harness.toml has no [member.{}] row", .0.0)]
    NoMember(MemberName),
    /// No table names the vendor's CLI.
    #[error("harness.toml has no [launcher.adapter.{0}] table")]
    NoAdapter(Vendor),
}

impl HarnessToml {
    /// The config in `build`, as the build pinned it.
    pub fn of(build: &Build) -> Result<HarnessToml, ConfigError> {
        let text = build.text(FILE)?;
        toml::from_str(&text).map_err(|source| {
            ConfigError::Build(BuildError::Toml {
                name: FILE.to_owned(),
                source: Box::new(source),
            })
        })
    }

    /// The member's row.
    pub fn member(&self, name: &MemberName) -> Result<&MemberRow, ConfigError> {
        self.member
            .get(&name.0)
            .ok_or_else(|| ConfigError::NoMember(name.clone()))
    }

    /// The vendor's CLI under `home`, with the launcher's `folder`.
    pub fn install(&self, vendor: Vendor, home: &Path, folder: PathBuf) -> Result<Install, ConfigError> {
        let row = self
            .launcher
            .adapter
            .get(&vendor)
            .ok_or(ConfigError::NoAdapter(vendor))?;
        Ok(Install {
            executable: home.join(&row.executable),
            model: row.model.clone(),
            folder,
        })
    }

    /// The skills each member gets, by their folder name.
    pub fn skills(&self) -> &[String] {
        &self.launcher.skills
    }
}
