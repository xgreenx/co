//! `server.toml`: what the machine has beside what every one gets, and what each repository's runs need of it.

use std::{
    collections::BTreeMap,
    path::{
        Component,
        PathBuf,
    },
};

use co_core::{
    Build,
    ConfigError,
    HttpsAddress,
    Refuses,
    Repo,
    attached::Sum,
};
use co_run::{
    Name,
    RepositoryRow,
    Rows,
};
use serde::Deserialize;

/// The file's name in the build folder.
const FILE: &str = "server.toml";

/// What the company's machine has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerTable {
    /// The script that sets what a repository needs and starts its command while there is no `usual`, from the build folder on.
    pub starts: Option<PathBuf>,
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
    /// What the runs of every repository need, below its own row. Without it the runs on the server read no row, and `starts`
    /// sets all there.
    pub usual: Option<RepositoryRow>,
    /// What the runs of a repository need beside that, by its name.
    #[serde(default)]
    pub repository: BTreeMap<Repo, RepositoryRow>,
}

impl ServerTable {
    /// The file's name in the build folder.
    pub const FILE: &str = FILE;

    /// The table in `build`; none without the file.
    pub fn of(build: &Build) -> Result<Option<ServerTable>, TableError> {
        let Some(table) = build.read_if_there::<ServerTable>(FILE)? else {
            return Ok(None);
        };
        let rows = table.repository.iter();
        let rows = rows.map(|(repository, row)| (repository.to_string(), row));
        let usual = table.usual.iter().map(|row| ("[usual]".to_owned(), row));
        for (repository, row) in rows.chain(usual) {
            let mut from = row.made.iter().map(|made| &made.from);
            if from.any(|from| !ServerTable::lies_in(from)) {
                return Err(TableError::Outside { repository });
            }
            for (tool, version) in &row.tools {
                let stands = table
                    .tool
                    .iter()
                    .any(|one| one.name == *tool && one.version == *version);
                if !stands {
                    return Err(TableError::NoTool {
                        repository,
                        tool: tool.clone(),
                        version: version.clone(),
                    });
                }
            }
        }
        Ok(Some(table))
    }

    /// Whether `from` names something, and nothing outside its repository.
    fn lies_in(from: &[PathBuf]) -> bool {
        let within = |part| matches!(part, Component::Normal(_) | Component::CurDir);
        !from.is_empty() && from.iter().all(|path| path.components().all(within))
    }

    /// What the runs of all repositories need there; none while the script sets that.
    pub fn rows(self) -> Option<Rows> {
        self.usual.is_some().then(|| self.each())
    }

    /// What the table says of the repositories, whoever sets it on the machine.
    pub fn each(self) -> Rows {
        Rows {
            usual: self.usual.unwrap_or_default(),
            each: self.repository,
        }
    }
}

/// Why the table is none.
#[derive(Debug, thiserror::Error)]
pub enum TableError {
    /// It does not read.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Something is made from nothing, or from what is not the repository's.
    #[error(
        "{FILE}: `from` of {repository} names no file, or one outside the repository"
    )]
    Outside {
        /// The repository.
        repository: String,
    },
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
