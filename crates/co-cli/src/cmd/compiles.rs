//! `build/compiles.toml`: what of this machine the builds of the indexes start and read in their sandbox.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::{
    Lent,
    Started,
};
use co_command::lock::{
    Lock,
    LockedPath,
    Variable,
};
use co_core::{
    Build,
    ConfigError,
    Home,
    IfThere as _,
};
use serde::Deserialize;

use super::hook::shelltoml::ShellToml;

/// The table in the build folder.
pub const FILE: &str = "compiles.toml";

/// The folders that a build gets beside the toolchain. Without the file there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// Those of programs, such as another language's compiler.
    #[serde(default)]
    starts: Vec<LockedPath>,
    /// Those of files, each by the variable that tells a build where it is.
    #[serde(default)]
    reads: BTreeMap<Variable, LockedPath>,
}

/// Why a build gets one of them not.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// Whoever runs this machine has not put it there.
    #[error(
        "{0} is not there: install what belongs in it, or take it out of build/{FILE}"
    )]
    Gone(LockedPath),
    /// It is no folder.
    #[error("{0} is no folder")]
    NoFolder(LockedPath),
    /// It holds the home folder.
    #[error("{0} holds the home folder")]
    Home(LockedPath),
    /// It holds what co keeps, or lies in it.
    #[error("{0} holds what co keeps, or lies in it")]
    State(LockedPath),
    /// The lock closes it, or something in it.
    #[error("{0} is closed by `{1}` of `[lock] places`, or holds what that closes")]
    Closed(LockedPath, LockedPath),
    /// Members can write there, and so choose what the daemon's builds start.
    #[error(
        "{0} can be written by members: name it in `[lock] kept` of build/shell.toml"
    )]
    Writable(LockedPath),
    /// The sandbox or the toolchain reads that variable itself.
    #[error(
        "`{0}` under `[reads]` is a name that the sandbox, cargo or the system reads: take another"
    )]
    Taken(Variable),
    /// It was not looked at.
    #[error("{0}: {1}")]
    Io(LockedPath, io::Error),
}

/// The variables that the sandbox sets.
const SET: [&str; 6] = [
    "HOME",
    "MACOSX_DEPLOYMENT_TARGET",
    "PATH",
    "RUSTC",
    "SDKROOT",
    "TMPDIR",
];
/// How the names of others begin by which cargo, rustup, the compiler or the system's loader changes what it does.
const LEADS: [&str; 4] = ["CARGO", "DYLD_", "RUSTC_", "RUSTUP_"];

/// Those that a build gets, and why it lacks others.
#[derive(Debug, Default)]
pub struct Given {
    /// The folders of programs.
    pub starts: Vec<Started>,
    /// The folders of files.
    pub reads: Vec<Lent>,
    /// Why others are not among them.
    pub refused: Vec<Refused>,
}

impl Given {
    /// Them as `co callers make` takes them.
    pub(crate) fn words(&self) -> Vec<String> {
        let starts = self.starts.iter().map(|one| format!("--starts={one}"));
        let reads = self.reads.iter().map(|one| format!("--reads={one}"));
        starts.chain(reads).collect()
    }
}

/// What no build may come near.
struct Closed {
    /// The home folder, by its path without links.
    home: PathBuf,
    /// What co keeps, by the same.
    state: PathBuf,
    /// The lock of the members' commands, each of its paths by its real one too.
    lock: Option<Lock>,
}

impl Machine {
    /// The table in `build`, read live.
    pub fn of(build: &Build) -> Result<Machine, ConfigError> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }

    /// What a build that begins now gets, as the folders and the lock of `build` stand in `home`.
    pub fn given(&self, build: &Build, home: &Home) -> Result<Given, ConfigError> {
        let mut given = Given::default();
        if self.starts.is_empty() && self.reads.is_empty() {
            return Ok(given);
        }
        let lock = ShellToml::of(build)?.lock;
        let closed = Closed::of(home, lock).map_err(|source| ConfigError::Read {
            name: FILE.to_owned(),
            source,
        })?;
        for path in &self.starts {
            match closed.opens(path) {
                Ok(folder) => {
                    let spelled = path.spelled(home.path());
                    let place = spelled.strip_prefix(home.path()).ok();
                    let place = place.map(Path::to_owned);
                    // Its path is whole, as the table's reading makes sure.
                    given.starts.extend(Started::at(folder, place).ok());
                }
                Err(refused) => given.refused.push(refused),
            }
        }
        for (variable, path) in &self.reads {
            let name = variable.to_string();
            if SET.contains(&name.as_str())
                || LEADS.iter().any(|lead| name.starts_with(lead))
            {
                given.refused.push(Refused::Taken(variable.clone()));
                continue;
            }
            match closed.opens(path) {
                Ok(folder) => given.reads.push(Lent {
                    variable: name,
                    folder,
                }),
                Err(refused) => given.refused.push(refused),
            }
        }
        Ok(given)
    }
}

impl Closed {
    fn of(home: &Home, lock: Option<Lock>) -> io::Result<Closed> {
        let state = home.state();
        let home = home.path().canonicalize()?;
        let lock = lock.filter(|lock| lock.on);
        let lock = lock.map(|lock| lock.standing(&home)).transpose()?;
        Ok(Closed {
            state: state.canonicalize().if_there()?.unwrap_or(state),
            lock: lock.map(|(lock, _)| lock),
            home,
        })
    }

    /// The folder at `path`, without links, where a build may have it.
    fn opens(&self, path: &LockedPath) -> Result<PathBuf, Refused> {
        let failed = |error| Refused::Io(path.clone(), error);
        let folder = path.spelled(&self.home).canonicalize().if_there();
        let folder = folder
            .map_err(failed)?
            .ok_or_else(|| Refused::Gone(path.clone()))?;
        if !fs::metadata(&folder).map_err(failed)?.is_dir() {
            return Err(Refused::NoFolder(path.clone()));
        }
        if self.home.starts_with(&folder) {
            return Err(Refused::Home(path.clone()));
        }
        if self.state.starts_with(&folder) || folder.starts_with(&self.state) {
            return Err(Refused::State(path.clone()));
        }
        // Where no lock holds the members, each of them writes there.
        let Some(lock) = &self.lock else {
            return Err(Refused::Writable(path.clone()));
        };
        if let Some(place) = lock.closes(&folder, &self.home).map_err(failed)? {
            return Err(Refused::Closed(path.clone(), place.clone()));
        }
        match lock.keeps(&folder, &self.home) {
            true => Ok(folder),
            false => Err(Refused::Writable(path.clone())),
        }
    }
}
