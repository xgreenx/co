//! A project's contracts as solc reads them, with the settings that forge tells.

use std::{
    collections::BTreeMap,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
};
use co_solc::{
    Solc,
    SolcError,
    Sources,
};
use serde::Deserialize;
use thiserror::Error;

use super::tree::Unit;
use crate::lints::LintRules;

/// How long forge may take.
const DEADLINE: Duration = Duration::from_secs(60);

/// Why a project's contracts did not read.
#[derive(Debug, Error)]
pub(crate) enum CompileError {
    /// Forge did not run, or failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// What forge printed is not what the lints know.
    #[error("forge printed something else: {0}")]
    Printed(serde_json::Error),
    /// The settings name no version by its number.
    #[error("foundry.toml names no version of solc, such as solc = \"0.8.33\"")]
    NoVersion,
    /// solc gave no trees.
    #[error(transparent)]
    Solc(#[from] SolcError),
    /// Those of the side before did not read; they are asked with the settings and the libraries of the side after.
    #[error(
        "as they stood before the change, with the settings and the libraries of now: {0}"
    )]
    Before(#[source] Box<CompileError>),
}

/// What forge says of a project, by its `foundry.toml` and its libraries.
#[derive(Debug, Deserialize)]
pub(crate) struct Settings {
    /// The folder of the contracts, below the project's.
    pub(crate) src: PathBuf,
    remappings: Vec<String>,
    solc: Option<String>,
    evm_version: Option<String>,
}

/// A Foundry project in a clone.
pub(crate) struct Project<'c> {
    /// Its folder.
    pub(crate) folder: PathBuf,
    /// The home folder, below which forge keeps the compilers.
    pub(crate) home: &'c Path,
    /// What starts the programs.
    pub(crate) runner: &'c dyn CommandRunner,
    /// Which compilers may start beside the official ones.
    pub(crate) rules: &'c LintRules,
}

/// A file as solc read it.
pub(crate) type Compiled = co_solc::Compiled<Unit>;

impl Project<'_> {
    /// What forge says of it.
    pub(crate) fn settings(&self) -> Result<Settings, CompileError> {
        let env = Env::current();
        let forge = env.real_tool("forge", &self.folder);
        let words = [
            forge.display().to_string(),
            "config".to_owned(),
            "--json".to_owned(),
        ];
        let command = Command::new(words, DEADLINE)
            .cwd(&self.folder)
            .env(env.real());
        let done = self.runner.run(&command)?.checked()?;
        serde_json::from_slice(&done.stdout).map_err(CompileError::Printed)
    }

    /// The tree of each file that `texts` holds, by its path below the project, and of what they import. A file of the
    /// project that `texts` lacks is read from the disk, as the libraries are.
    pub(crate) fn trees(
        &self,
        settings: &Settings,
        texts: &BTreeMap<&str, &str>,
    ) -> Result<BTreeMap<String, Compiled>, CompileError> {
        // The settings of a change may name a program in its own folder instead, which is never started.
        let version = settings.solc.as_deref();
        let version = version.filter(|version| Solc::is_version(version));
        let version = version.ok_or(CompileError::NoVersion)?;
        let solc = Solc::kept(version, self.home, self.rules.solc(version))?;
        let sources = Sources {
            texts,
            remappings: &settings.remappings,
            evm_version: settings.evm_version.as_deref(),
            folder: Some(&self.folder),
        };
        Ok(solc.trees(&sources, self.runner)?)
    }
}
