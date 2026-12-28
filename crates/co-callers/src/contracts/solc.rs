//! The Solidity compilers that this machine has, and the syntax trees that one gives of contracts.

use crate::contracts::{
    lints::Unit,
    tree::Node,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    IfThere as _,
    Refuses,
    RunError,
    pattern,
    regex::Regex,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    str::FromStr,
    sync::LazyLock,
    time::Duration,
};

/// Where forge keeps the compilers, below the home folder.
const KEPT: [&str; 3] = [
    ".svm",
    "Library/Application Support/svm",
    ".local/share/svm",
];
/// How long one may read contracts.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// The output that holds a file's syntax tree.
const TREE: &str = "ast";

/// One bound of the versions that a file allows.
static BOUND: LazyLock<Regex> =
    pattern!(r"(\^|~|>=|<=|>|<|=)?\s*v?(\d+)(?:\.(\d+))?(?:\.(\d+))?");

/// The version of a compiler, such as `0.8.33`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Version([u32; 3]);

/// A text that is no version: nothing but one names a program.
#[derive(Debug, thiserror::Error)]
#[error("no version of solc")]
pub(crate) struct NoVersion;

impl FromStr for Version {
    type Err = NoVersion;

    fn from_str(text: &str) -> Result<Version, NoVersion> {
        let numbers = text.split('.').map(str::parse::<u32>);
        let numbers: Vec<u32> =
            numbers.collect::<Result<_, _>>().map_err(|_| NoVersion)?;
        let version = Version(numbers.try_into().map_err(|_| NoVersion)?);
        // `+0.8.1` and `0.08.1` parse too.
        (version.to_string() == text)
            .then_some(version)
            .ok_or(NoVersion)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Version([major, minor, patch]) = self;
        write!(f, "{major}.{minor}.{patch}")
    }
}

impl Version {
    /// Whether `bounds`, what a `pragma solidity` says, hold it.
    pub(crate) fn is_within(self, bounds: &str) -> bool {
        let Version(own) = self;
        bounds.split("||").any(|either| {
            let bounds: Vec<_> = BOUND.captures_iter(either).collect();
            !bounds.is_empty()
                && bounds.iter().all(|bound| {
                    let given: Vec<u32> = (2..5)
                        .filter_map(|part| bound.get(part)?.as_str().parse().ok())
                        .collect();
                    let same = |count: usize| {
                        own.iter()
                            .zip(&given)
                            .take(count)
                            .all(|(one, other)| one == other)
                    };
                    let order = own.as_slice().cmp(&given);
                    match bound.get(1).map(|sign| sign.as_str()) {
                        // Below version 1 the second number tells of what no longer fits.
                        Some("^" | "~") => order.is_ge() && same(2),
                        Some(">=") => order.is_ge(),
                        Some("<=") => order.is_le() || same(3),
                        Some(">") => order.is_gt() && !same(3),
                        Some("<") => order.is_lt(),
                        _ => same(3),
                    }
                })
        })
    }
}

/// The compilers that forge installed on this machine, by their versions.
#[derive(Debug)]
pub(crate) struct Installed(pub(crate) BTreeMap<Version, Solc>);

impl Installed {
    /// Those below the folder `home`. A link is none: it could lead to any program.
    pub(crate) fn below(home: &Path) -> io::Result<Installed> {
        let mut found = BTreeMap::new();
        for folder in KEPT.map(|folder| home.join(folder)) {
            let Some(entries) = fs::read_dir(folder).if_there()? else {
                continue;
            };
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                let Some(version) = name.to_str().and_then(|name| name.parse().ok())
                else {
                    continue;
                };
                let program = entry.path().join(format!("solc-{version}"));
                let is_file = fs::symlink_metadata(&program)
                    .if_there()?
                    .is_some_and(|program| program.is_file());
                if entry.file_type()?.is_dir() && is_file {
                    found
                        .entry(version)
                        .or_insert(Solc(program.canonicalize()?));
                }
            }
        }
        Ok(Installed(found))
    }
}

/// A compiler, by its path without links.
#[derive(Clone, Debug)]
pub(crate) struct Solc(pub(crate) PathBuf);

/// Contracts to read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sources<'s> {
    /// The text of each file by its path, as the others import it.
    pub(crate) texts: &'s BTreeMap<String, String>,
    /// Which paths stand for which others, in solc's words.
    pub(crate) remappings: &'s [String],
    /// The chain's rules they are written for; the compiler's own without one.
    pub(crate) evm_version: Option<&'s str>,
}

/// What solc is asked.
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

/// What it answers.
#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Answered<T> {
    #[serde(default)]
    errors: Vec<Fault>,
    #[serde(default)]
    sources: BTreeMap<String, Compiled<T>>,
}

#[derive(Deserialize)]
struct Fault {
    severity: Severity,
    message: String,
}

#[derive(Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Error,
    Info,
    Warning,
}

#[derive(Deserialize)]
struct Compiled<T> {
    ast: T,
}

/// The syntax tree of each file, by its path.
pub(crate) struct Trees {
    /// Every node in one form, by which the calls are read.
    pub(crate) nodes: BTreeMap<String, Node>,
    /// Each kind of node with its own parts, by which the lints follow a call; or why the tree has another form, as that of
    /// an old compiler has.
    pub(crate) units: Result<BTreeMap<String, Unit>, SolcError>,
}

/// Why it gave no trees.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SolcError {
    /// It did not end well.
    #[error(transparent)]
    Run(#[from] RunError),
    /// What it is asked was not written.
    #[error("the question to solc: {0}")]
    Asked(serde_json::Error),
    /// Its answer has another form.
    #[error("the answer of solc: {0}")]
    Answered(serde_json::Error),
    /// It refuses the contracts, in its own words, which may be theirs.
    #[error("solc refuses the contracts: {0}")]
    Refused(String),
}

impl Refuses for SolcError {}

impl<T> Answered<T> {
    fn trees(self) -> BTreeMap<String, T> {
        let sources = self.sources.into_iter();
        sources.map(|(path, one)| (path, one.ast)).collect()
    }
}

impl Solc {
    /// The trees of `sources`. The compiler gets every text by its input, and starts in the empty
    /// folder `at`, below which alone it reads.
    pub(crate) fn trees(
        &self,
        sources: &Sources<'_>,
        at: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Trees, SolcError> {
        let texts = sources.texts.iter();
        let asked = Asked {
            language: "Solidity",
            sources: texts
                .map(|(path, content)| (path.as_str(), Content { content }))
                .collect(),
            settings: Settings {
                remappings: sources.remappings,
                evm_version: sources.evm_version,
                output_selection: [("*", [("", [TREE])].into())].into(),
            },
        };
        let asked = serde_json::to_vec(&asked).map_err(SolcError::Asked)?;
        let words = [
            &*self.0.to_string_lossy(),
            "--standard-json",
            "--base-path",
            ".",
        ];
        let command = Command::new(words.map(str::to_owned), LONGEST)
            .cwd(at)
            .env(Env::default())
            .input(asked);
        let done = runner.run(&command)?.checked()?;
        let answered: Answered<Node> =
            serde_json::from_slice(&done.stdout).map_err(SolcError::Answered)?;
        let mut faults = answered.errors.iter();
        match faults.find(|fault| fault.severity == Severity::Error) {
            Some(fault) => Err(SolcError::Refused(fault.message.replace('\n', " "))),
            None => {
                let units = serde_json::from_slice::<Answered<Unit>>(&done.stdout);
                Ok(Trees {
                    nodes: answered.trees(),
                    units: units.map(Answered::trees).map_err(SolcError::Answered),
                })
            }
        }
    }
}
