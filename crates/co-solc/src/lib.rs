//! solc, asked for the syntax tree of contracts and for no bytecode.
//!
//! A file starts only where its sha256 is that of an official build, or one that the caller names besides: the settings of a
//! repository choose a version by its number, and never a program.

#![deny(dead_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::unwrap_used
)]

mod sums;

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};
use sha2::{
    Digest as _,
    Sha256,
};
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

/// How long solc may take.
const DEADLINE: Duration = Duration::from_secs(60);
/// What asks solc for a file's tree.
const TREE: &str = "ast";
/// Where forge keeps the compilers, below the home folder.
const KEPT: [&str; 3] = [
    ".svm",
    "Library/Application Support/svm",
    ".local/share/svm",
];

/// Why there are no trees.
#[derive(Debug, thiserror::Error)]
pub enum SolcError {
    /// It did not run, or failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// What it printed has another form.
    #[error("solc printed something else: {0}")]
    Printed(serde_json::Error),
    /// The question does not write.
    #[error("the question to solc: {0}")]
    Asked(serde_json::Error),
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
    /// Its file is no official build of the version, nor one that the caller named.
    #[error(
        "no sum of solc {version} is known that {} has, so it is not started: its sha256 is {sum}", path.display()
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
}

/// A file of solc that may start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solc(PathBuf);

/// What solc is asked, in its own words.
#[derive(Serialize)]
struct Asked<'a> {
    language: &'static str,
    sources: BTreeMap<&'a str, Content<'a>>,
    settings: Settings<'a>,
}

#[derive(Serialize)]
struct Content<'a> {
    content: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings<'a> {
    remappings: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    evm_version: Option<&'a str>,
    /// For each file, for what of it, which outputs.
    output_selection: BTreeMap<&'static str, BTreeMap<&'static str, [&'static str; 1]>>,
}

/// What solc answers.
#[derive(Deserialize)]
struct Answered<U> {
    #[serde(default)]
    errors: Vec<Fault>,
    #[serde(default = "BTreeMap::new")]
    sources: BTreeMap<String, Compiled<U>>,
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

/// A file as solc read it, its tree as far as `U` holds it.
#[derive(Debug, Deserialize)]
pub struct Compiled<U> {
    /// Its number in the places of this compile.
    pub id: i64,
    /// Its tree.
    #[serde(rename = "ast")]
    pub unit: U,
}

/// Contracts to read.
#[derive(Clone, Copy, Debug)]
pub struct Sources<'s> {
    /// The text of each file by its path, as the others import it.
    pub texts: &'s BTreeMap<&'s str, &'s str>,
    /// Which paths stand for which others, in solc's words.
    pub remappings: &'s [String],
    /// The chain's rules they are written for; the compiler's own without one.
    pub evm_version: Option<&'s str>,
    /// The folder below which solc may read what they import and `texts` lacks; none where it may read nothing.
    pub folder: Option<&'s Path>,
}

impl Solc {
    /// The versions whose official builds are known, the oldest first.
    pub fn known() -> impl Iterator<Item = &'static str> {
        sums::SUMS.iter().map(|(version, _)| *version)
    }

    /// Whether `version` is three numbers, and so no path to a program.
    pub fn is_version(version: &str) -> bool {
        let is_number = |part: &str| {
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
        };
        version.split('.').count() == 3 && version.split('.').all(is_number)
    }

    /// The file that forge keeps of `version` below `home`, where its sum is an official build's or one of `more`.
    pub fn kept(version: &str, home: &Path, more: &[String]) -> Result<Solc, SolcError> {
        let at = |folder: &str| {
            let folder = home.join(folder).join(version);
            folder.join(format!("solc-{version}"))
        };
        let mut places = KEPT.iter().map(|folder| at(folder));
        let path = places
            .find(|place| place.is_file())
            .unwrap_or_else(|| at(KEPT[0]));
        let file = match fs::read(&path) {
            Ok(file) => file,
            Err(error) => {
                return Err(SolcError::NoCompiler {
                    version: version.to_owned(),
                    path,
                    error,
                });
            }
        };
        let sum = hex::encode(Sha256::digest(file));
        let official = sums::SUMS.iter().filter(|(known, _)| *known == version);
        let mut official = official.flat_map(|(_, sums)| sums.iter());
        if more.contains(&sum) || official.any(|known| *known == sum) {
            return Ok(Solc(path));
        }
        Err(SolcError::OtherCompiler {
            version: version.to_owned(),
            path,
            sum,
        })
    }

    /// The tree of each of `sources` and of what they import, by its path.
    pub fn trees<U: DeserializeOwned>(
        &self,
        sources: &Sources<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<BTreeMap<String, Compiled<U>>, SolcError> {
        let texts = sources.texts.iter();
        let asked = Asked {
            language: "Solidity",
            sources: texts
                .map(|(path, content)| (*path, Content { content }))
                .collect(),
            settings: Settings {
                remappings: sources.remappings,
                evm_version: sources.evm_version,
                output_selection: [("*", [("", [TREE])].into())].into(),
            },
        };
        let asked = serde_json::to_vec(&asked).map_err(SolcError::Asked)?;
        let words = [
            self.0.display().to_string(),
            "--standard-json".to_owned(),
            "--base-path".to_owned(),
            ".".to_owned(),
        ];
        // It reads below its folder: its own holds nothing else than itself.
        let own = self.0.parent().unwrap_or(Path::new("/var/empty"));
        let command = Command::new(words, DEADLINE)
            .cwd(sources.folder.unwrap_or(own))
            // It reads what others wrote, so it gets nothing of its caller's.
            .env(Env::default())
            .input(asked);
        let done = runner.run(&command)?.checked()?;
        Solc::read(&done.stdout)
    }

    /// The trees in what solc printed.
    pub fn read<U: DeserializeOwned>(
        printed: &[u8],
    ) -> Result<BTreeMap<String, Compiled<U>>, SolcError> {
        let answered: Answered<U> =
            serde_json::from_slice(printed).map_err(SolcError::Printed)?;
        let mut faults = answered.errors.into_iter();
        match faults.find(|fault| fault.severity == Severity::Error) {
            Some(fault) => {
                let whole = fault.formatted_message.unwrap_or(fault.message);
                Err(SolcError::Refused(whole.trim().replace('\n', " ")))
            }
            None => Ok(answered.sources),
        }
    }
}
