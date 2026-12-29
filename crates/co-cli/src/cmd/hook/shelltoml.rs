//! `build/shell.toml`: what the hook refuses of a member's command, the labels of its containers, and its lock.

use std::collections::BTreeMap;

use co_command::lock::Lock;
use co_core::{
    Build,
    ConfigError,
    Positions,
    Switches,
};
use co_docker::Labels;
use co_run::ProgramFolders;
use serde::Deserialize;

/// The table in the build folder.
pub const FILE: &str = "shell.toml";

/// `build/shell.toml`: whether a Bash line that names a closed path is refused, where programs are looked for, the labels of
/// a member's containers, and the lock of its commands. Without the file there is none of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellToml {
    /// Whether a line that names a path `.claude/settings.json` closes is refused.
    #[serde(default)]
    pub(crate) closed: bool,
    /// Whether a command whose check crashes is refused.
    #[serde(default)]
    pub(crate) refuse_crashed: bool,
    /// The folders where programs are looked for; those of rustup and Foundry without it.
    #[serde(default)]
    pub(crate) program_folders: Option<ProgramFolders>,
    /// What a member does instead of using a path that a rule closes, by the rule as `.claude/settings.json` spells it.
    #[serde(default)]
    pub(crate) instead: BTreeMap<String, String>,
    /// The labels of a member's containers; without them none gets one.
    #[serde(default)]
    pub(crate) container: Option<Labels>,
    /// The lock of macOS that a member's commands start under; without it none does.
    #[serde(default)]
    pub(crate) lock: Option<Lock>,
}

impl Switches for ShellToml {
    fn switches(&self) -> Positions {
        let ShellToml {
            closed,
            refuse_crashed,
            lock,
            program_folders: _,
            instead: _,
            container: _,
        } = self;
        [
            ("closed", *closed),
            ("refuse_crashed", *refuse_crashed),
            ("lock.on", lock.as_ref().is_some_and(|lock| lock.on)),
        ]
        .map(|(key, is_on)| (key.to_owned(), is_on.into()))
        .into()
    }
}

impl ShellToml {
    /// The table in `build`, read live, so a change holds from the next command on.
    pub fn of(build: &Build) -> Result<ShellToml, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// The folders where a program that co starts is looked for, by the table in `build`. One that does not read stops none
    /// of them, since the update that could read it is one too: the usual folders serve then.
    pub(crate) fn folders(build: &Build) -> ProgramFolders {
        match ShellToml::of(build) {
            Ok(shell) => shell.program_folders.unwrap_or_default(),
            Err(error) => {
                tracing::warn!(%error, "programs are looked for in the usual folders");
                ProgramFolders::default()
            }
        }
    }
}
