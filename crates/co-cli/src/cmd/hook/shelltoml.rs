//! `build/shell.toml`: where programs are looked for, the labels of a member's containers, and the lock of its commands.

use std::path::{
    Path,
    PathBuf,
};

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

/// `build/shell.toml`: where programs are looked for, the labels of a member's containers, and the lock of its commands.
/// Without the file there is none of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellToml {
    /// The folders where programs are looked for; those of rustup and Foundry without it.
    #[serde(default)]
    pub(crate) program_folders: Option<ProgramFolders>,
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
            lock,
            program_folders: _,
            container: _,
        } = self;
        let is_locked = lock.as_ref().is_some_and(|lock| lock.on);
        [("lock.on".to_owned(), is_locked.into())].into()
    }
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
