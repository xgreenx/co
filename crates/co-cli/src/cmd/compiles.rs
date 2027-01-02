//! `build/compiles.toml`: what of this machine the builds of the indexes start and read in their sandbox, the features that
//! they read each repository with, and how much one may take.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    num::NonZeroU64,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_callers::{
    Feature,
    Lent,
    Limits,
    ReadBy,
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
    Repo,
};
use co_lints::KeptRules;
use jiff::SignedDuration;
use serde::Deserialize;

use super::hook::shelltoml::ShellToml;

/// The table in the build folder.
pub const FILE: &str = "compiles.toml";

/// The folders that a build gets beside the toolchain, and how it reads the code. Without the file there is no folder, no
/// feature and no limit but the usual ones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    /// Those of programs, such as another language's compiler.
    #[serde(default)]
    starts: Vec<LockedPath>,
    /// Those of files, each by the variable that tells a build where it is.
    #[serde(default)]
    reads: BTreeMap<Variable, LockedPath>,
    /// The features of each repository that are on beside those that cargo has on by itself.
    #[serde(default)]
    features: BTreeMap<Repo, BTreeSet<Feature>>,
    /// The repositories whose indexes keep the code of their functions.
    #[serde(default)]
    functions: BTreeSet<Repo>,
    /// How much one build may take.
    #[serde(default)]
    limits: Most,
    /// How long what the builds made stays.
    #[serde(default)]
    keeps: Keeps,
}

/// How long what the builds made stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Keeps {
    /// For how many days the index of a head that a review was given at, once its request merged or closed.
    reviewed_days: u16,
}

impl Default for Keeps {
    fn default() -> Keeps {
        Keeps { reviewed_days: 3 }
    }
}

/// The limits of the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
struct Most(Limits);

/// The limits as they are written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    /// The time for one language's part of the code, such as `30m`: all of it takes three times that at the most.
    part: Option<SignedDuration>,
    /// How many MB the facts of its crates take together.
    facts_mb: Option<NonZeroU64>,
}

/// A time that no build can be given.
#[derive(Debug, thiserror::Error)]
#[error("`part` is {0:#}: a build takes a minute at the least and a day at the most")]
struct NoPartTime(SignedDuration);

impl TryFrom<Written> for Most {
    type Error = NoPartTime;

    fn try_from(written: Written) -> Result<Most, NoPartTime> {
        let mut limits = Limits::USUAL;
        if let Some(part) = written.part {
            let may_be = SignedDuration::from_mins(1)..=SignedDuration::from_hours(24);
            limits.part = Duration::try_from(part)
                .ok()
                .filter(|_| may_be.contains(&part))
                .ok_or(NoPartTime(part))?;
        }
        if let Some(facts_mb) = written.facts_mb {
            limits.facts_mb = facts_mb.get();
        }
        Ok(Most(limits))
    }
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
    /// The table in `build`, read live. A repository that keeps checks has the code of its functions kept too: they read it.
    pub fn of(build: &Build) -> Result<Machine, ConfigError> {
        let mut table: Machine = build.read_if_there(FILE)?.unwrap_or_default();
        match KeptRules::of(build) {
            Ok(rules) => table.functions.extend(rules.repos().cloned()),
            Err(error) => {
                tracing::warn!(%error, "no index has the code of its functions for the kept checks");
            }
        }
        Ok(table)
    }

    /// Whether it names a folder of files.
    pub(crate) fn lends(&self) -> bool {
        !self.reads.is_empty()
    }

    /// How long the index of a reviewed head stays once its request is over.
    pub(crate) fn keeps_reviewed(&self) -> SignedDuration {
        SignedDuration::from_hours(24 * i64::from(self.keeps.reviewed_days))
    }

    /// Whether the index of `repo` keeps the code of its functions.
    pub(crate) fn keeps_functions(&self, repo: &Repo) -> bool {
        self.functions.contains(repo)
    }

    /// How the code of `repo` is read.
    pub(crate) fn read_by(&self, repo: &Repo) -> ReadBy {
        ReadBy {
            features: self.features.get(repo).cloned().unwrap_or_default(),
            limits: self.limits.0,
            functions: self.keeps_functions(repo),
            target: None,
        }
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
            if Lent::is_taken(&name) {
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
