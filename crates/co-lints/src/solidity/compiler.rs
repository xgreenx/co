//! solc, asked for the syntax tree of a project's contracts and for no bytecode.

use std::{
    collections::BTreeMap,
    fs,
    io,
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
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use super::tree::Unit;
use crate::lints::LintRules;

/// How long forge or solc may take.
const DEADLINE: Duration = Duration::from_secs(60);
/// What asks solc for a file's tree.
const TREE: &str = "ast";

/// Why a project's contracts did not read.
#[derive(Debug, Error)]
pub(crate) enum CompileError {
    /// A program did not run, or failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// What it printed is not what the lints know.
    #[error("{program} printed something else: {error}")]
    Printed {
        /// Which.
        program: &'static str,
        /// Why.
        error: serde_json::Error,
    },
    /// The settings name no version by its number.
    #[error("foundry.toml names no version of solc, such as solc = \"0.8.33\"")]
    NoVersion,
    /// The version is not on this machine.
    #[error("solc {version} is not at {}: {error}", path.display())]
    NoCompiler {
        /// Which.
        version: String,
        /// Where forge would have it.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// Its file is not one that the settings of the lints name for the version.
    #[error(
        "lints.toml names no sum of solc {version} that {} has, so it is not started: its sha256 is {sum}", path.display()
    )]
    OtherCompiler {
        /// Which.
        version: String,
        /// The file.
        path: PathBuf,
        /// What it has, in hex.
        sum: String,
    },
    /// The contracts are wrong, or a library is not there.
    #[error("solc refuses them: {0}")]
    Refused(String),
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
    /// Which compilers may start.
    pub(crate) rules: &'c LintRules,
}

/// What solc is asked, in its own words.
#[derive(Serialize)]
struct Asked<'a> {
    language: &'static str,
    sources: BTreeMap<&'a str, Content<'a>>,
    settings: AskedSettings<'a>,
}

#[derive(Serialize)]
struct Content<'a> {
    content: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AskedSettings<'a> {
    remappings: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    evm_version: Option<&'a str>,
    /// For each file, for what of it, which outputs.
    output_selection: BTreeMap<&'static str, BTreeMap<&'static str, [&'static str; 1]>>,
}

/// What solc answers.
#[derive(Deserialize)]
struct Answered {
    #[serde(default)]
    errors: Vec<Fault>,
    #[serde(default)]
    sources: BTreeMap<String, Compiled>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fault {
    severity: Severity,
    message: String,
    #[serde(default)]
    formatted_message: Option<String>,
}

#[derive(Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Error,
    Info,
    Warning,
}

/// A file as solc read it.
#[derive(Debug, Deserialize)]
pub(crate) struct Compiled {
    /// Its number in the places of this compile.
    pub(crate) id: i64,
    /// Its tree.
    #[serde(rename = "ast")]
    pub(crate) unit: Unit,
}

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
        serde_json::from_slice(&done.stdout).map_err(|error| CompileError::Printed {
            program: "forge",
            error,
        })
    }

    /// The tree of each file that `texts` holds, by its path below the project, and of what they import. A file of the
    /// project that `texts` lacks is read from the disk, as the libraries are.
    pub(crate) fn trees(
        &self,
        settings: &Settings,
        texts: &BTreeMap<&str, &str>,
    ) -> Result<BTreeMap<String, Compiled>, CompileError> {
        let sources = texts
            .iter()
            .map(|(path, content)| (*path, Content { content }));
        let asked = Asked {
            language: "Solidity",
            sources: sources.collect(),
            settings: AskedSettings {
                remappings: &settings.remappings,
                evm_version: settings.evm_version.as_deref(),
                output_selection: [("*", [("", [TREE])].into())].into(),
            },
        };
        let asked =
            serde_json::to_vec(&asked).map_err(|error| CompileError::Printed {
                program: "co",
                error,
            })?;
        let words = [
            settings
                .compiler(self.home, self.rules)?
                .display()
                .to_string(),
            "--standard-json".to_owned(),
            "--base-path".to_owned(),
            ".".to_owned(),
        ];
        let command = Command::new(words, DEADLINE)
            .cwd(&self.folder)
            .env(Env::current().real())
            .input(asked);
        let done = self.runner.run(&command)?.checked()?;
        Self::read(&done.stdout)
    }

    /// The trees in what solc printed.
    pub(crate) fn read(
        printed: &[u8],
    ) -> Result<BTreeMap<String, Compiled>, CompileError> {
        let answered: Answered =
            serde_json::from_slice(printed).map_err(|error| CompileError::Printed {
                program: "solc",
                error,
            })?;
        let mut faults = answered.errors.into_iter();
        match faults.find(|fault| fault.severity == Severity::Error) {
            Some(fault) => {
                let whole = fault.formatted_message.unwrap_or(fault.message);
                Err(CompileError::Refused(whole.trim().replace('\n', " ")))
            }
            None => Ok(answered.sources),
        }
    }
}

impl Settings {
    /// The compiler that forge keeps for the version the project names, where `rules` name its sum. The settings of a change
    /// may name a program in its own folder instead, which is never started.
    fn compiler(&self, home: &Path, rules: &LintRules) -> Result<PathBuf, CompileError> {
        let version = self.solc.as_deref().ok_or(CompileError::NoVersion)?;
        let numbers = version.split('.');
        let is_number = |part: &str| {
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
        };
        if numbers.clone().count() != 3 || !numbers.clone().all(is_number) {
            return Err(CompileError::NoVersion);
        }
        let kept = [
            ".svm",
            "Library/Application Support/svm",
            ".local/share/svm",
        ];
        let at = |folder: &Path| folder.join(version).join(format!("solc-{version}"));
        let mut places = kept.iter().map(|folder| at(&home.join(folder)));
        let first = at(&home.join(".svm"));
        let path = places.find(|place| place.is_file()).unwrap_or(first);
        let file = match fs::read(&path) {
            Ok(file) => file,
            Err(error) => {
                return Err(CompileError::NoCompiler {
                    version: version.to_owned(),
                    path,
                    error,
                });
            }
        };
        let sum = hex::encode(Sha256::digest(file));
        match rules.solc(version).contains(&sum) {
            true => Ok(path),
            false => Err(CompileError::OtherCompiler {
                version: version.to_owned(),
                path,
                sum,
            }),
        }
    }
}
