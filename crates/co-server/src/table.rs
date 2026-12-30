//! `server.toml`: what the machine has beside what every one gets, and what each repository's runs need of it.

use std::{
    collections::BTreeMap,
    path::PathBuf,
};

use co_core::{
    Build,
    ConfigError,
    HttpsAddress,
    Refuses,
    checked_text,
};
use regex::Regex;
use serde::Deserialize;

/// The file's name in the build folder.
const FILE: &str = "server.toml";

/// What the company's machine has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerTable {
    /// The script that brings what a repository needs and starts its command, from the build folder on.
    pub starts: PathBuf,
    /// Ubuntu's packages, and those of `source`.
    #[serde(default)]
    pub packages: Vec<Name>,
    /// Further places that packages come from.
    #[serde(default)]
    pub source: Vec<Source>,
    /// The Rust toolchains that stand before the first run asks for them.
    #[serde(default)]
    pub toolchain: Vec<Toolchain>,
    /// The programs that come as a file of their maker.
    #[serde(default)]
    pub tool: Vec<Tool>,
    /// What none of the above brings.
    #[serde(default)]
    pub need: Vec<Own>,
    /// What the runs of a repository need, by its name.
    #[serde(default)]
    pub repository: BTreeMap<String, RepositoryRow>,
}

impl ServerTable {
    /// The table in `build`; none without the file.
    pub fn of(build: &Build) -> Result<Option<ServerTable>, TableError> {
        let Some(table) = build.read_if_there::<ServerTable>(FILE)? else {
            return Ok(None);
        };
        for (repository, row) in &table.repository {
            for (tool, version) in &row.tools {
                let stands = table
                    .tool
                    .iter()
                    .any(|one| one.name == *tool && one.version == *version);
                if !stands {
                    return Err(TableError::NoTool {
                        repository: repository.clone(),
                        tool: tool.clone(),
                        version: version.clone(),
                    });
                }
            }
        }
        Ok(Some(table))
    }
}

/// Why the table is none.
#[derive(Debug, thiserror::Error)]
pub enum TableError {
    /// It does not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A repository names a version that no `[[tool]]` brings.
    #[error("{FILE}: {repository} uses {tool} {version}, which no [[tool]] brings")]
    NoTool {
        /// The repository.
        repository: String,
        /// The tool.
        tool: Name,
        /// Its version.
        version: Name,
    },
}

impl Refuses for TableError {}

/// A name or a version, which is one word of a shell and one part of a path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Name(String);

/// Why a word is no name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no name: letters, digits and `.+_-`, a letter or digit first")]
pub struct NoName(String);

checked_text!(
    Name,
    |text| {
        text.starts_with(|sign: char| sign.is_ascii_alphanumeric())
            && text
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || ".+_-".contains(sign))
    },
    NoName,
    NoName
);

/// The SHA-256 of a file, in hex.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Sum(String);

/// Why a word is no checksum.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no SHA-256: 64 digits of hex in small letters")]
pub struct NoSum(String);

checked_text!(
    Sum,
    |text| text.len() == 64
        && text
            .bytes()
            .all(|sign| matches!(sign, b'0'..=b'9' | b'a'..=b'f')),
    NoSum,
    NoSum
);

/// A regular expression.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Pattern(String);

/// Why a text is no pattern.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is no regular expression")]
pub struct NoPattern(String);

checked_text!(
    Pattern,
    |text| Regex::new(text).is_ok(),
    NoPattern,
    NoPattern
);

/// A place that packages come from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// What it is called here.
    pub name: Name,
    /// Where its key lies.
    pub key: HttpsAddress,
    /// The key's checksum.
    pub sha256: Sum,
    /// Its address, its suite and its parts, as they end a line of apt's `sources.list`.
    pub from: String,
}

/// A Rust toolchain.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Toolchain {
    /// Its version, as `rustup` takes it.
    pub version: Name,
    /// Its parts beside the compiler and cargo.
    #[serde(default)]
    pub components: Vec<Name>,
}

/// A program that comes as a file of its maker. It stands in `/opt/<name>/<version>`, its programs in `bin` there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// Its name.
    pub name: Name,
    /// Its version.
    pub version: Name,
    /// Where its file lies.
    pub url: HttpsAddress,
    /// The file's checksum.
    pub sha256: Sum,
    /// What the file is.
    pub unpack: Unpack,
    /// The shell lines that finish it, run by root in its folder, with its `bin` first on `PATH`.
    #[serde(default)]
    pub then: String,
}

/// What a tool's file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unpack {
    /// An archive of one folder, whose content is the tool's.
    Folder,
    /// An archive of programs.
    Programs,
    /// The program itself.
    Program,
}

/// Who runs the lines of a need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum User {
    /// Root.
    #[default]
    Root,
    /// `dev`, the user of all runs, in its home.
    Dev,
}

/// A need in the company's own words.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    /// What the machine has with it.
    pub name: String,
    /// The shell lines that succeed where it stands, and change nothing.
    pub stands: String,
    /// The shell lines that bring it.
    pub brings: String,
    /// Who runs both.
    #[serde(default, rename = "as")]
    pub user: User,
}

/// What the runs of one repository need.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryRow {
    /// The Rust toolchain of a repository without a `rust-toolchain.toml`.
    pub toolchain: Option<Name>,
    /// The versions of its tools.
    #[serde(default)]
    pub tools: BTreeMap<Name, Name>,
    /// The variables of its runs.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// What stands before its command starts, in this order.
    #[serde(default)]
    pub made: Vec<Made>,
    /// The variable that names an empty database of the run's folder, where it needs one.
    pub database: Option<Name>,
    /// A name that one run holds at a time, such as a port that the tests fix.
    pub alone: Option<Name>,
}

/// What a command makes from files, again only once these changed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Made {
    /// The files and folders.
    pub from: Vec<PathBuf>,
    /// The command, for a shell.
    pub run: String,
    /// The pattern of the commands that need it, on the words a member typed; each one without it.
    pub when: Option<Pattern>,
}
