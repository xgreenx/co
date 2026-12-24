//! The checks duty: runs the company's own programs in `build/checks/`, which `build/checks.toml` names, each at its
//! pace, and sends what one prints. One that needs Docker also waits until it answers.

use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use co_core::{Command, CommandRunner, Env, ProgramFile, RunError};
use co_messages::messages::record::Wake;
use jiff::{Span, SpanRelativeTo, Timestamp};
use serde::{Deserialize, Serialize};

use crate::dockerkeep::DockerHeard;
use crate::duty::{Duty, News, RETRY, Tell};

/// The folder of the checks' programs, from the main checkout's root.
const PROGRAMS: &str = "build/checks";
/// How long a check has to end before it is stopped.
const DEADLINE: Duration = Duration::from_secs(120);
/// How many characters of what a check prints are sent.
const LONGEST: usize = 4_000;
/// The daemon's variables a check gets: whose home, where programs are, and the locale.
const KEPT: [&str; 5] = ["HOME", "PATH", "LANG", "LC_ALL", "LC_CTYPE"];

/// A program of the company's own.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// What its last run is recorded under, and its log lines name.
    pub name: String,
    /// The program, in the folder [`PROGRAMS`].
    pub run: ProgramFile,
    /// How long after a run the next one is due.
    pub every: Every,
    /// What has to answer before it runs; none for one that runs once it is due.
    pub needs: Option<Needs>,
    /// Who hears what it prints, as `co msg send` addresses them.
    pub to: String,
}

/// What a check that is due waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    /// Docker, from its answer to a member's hold until its machine goes off.
    Docker,
}

/// A check's pace: `10m`, `1d`, a day being 24 hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Every(Duration);

/// Text that is no pace.
#[derive(Debug, thiserror::Error)]
pub enum NoPace {
    /// It is no length of time.
    #[error(transparent)]
    Length(#[from] jiff::Error),
    /// It is under a minute, or negative.
    #[error("a check runs once a minute at most, not every {0}")]
    Short(String),
}

impl TryFrom<String> for Every {
    type Error = NoPace;

    fn try_from(text: String) -> Result<Every, NoPace> {
        let length = text.parse::<Span>()?.to_duration(SpanRelativeTo::days_are_24_hours())?;
        match Duration::try_from(length) {
            Ok(length) if length >= Duration::from_secs(60) => Ok(Every(length)),
            _ => Err(NoPace::Short(text)),
        }
    }
}

/// `build/checks.toml`: its rows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChecksFile {
    #[serde(default)]
    check: Vec<Check>,
}

/// Why `build/checks.toml` gave no checks.
#[derive(Debug, thiserror::Error)]
pub enum ChecksFileError {
    /// The file did not read.
    #[error("{path}: {source}")]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file is no list of checks.
    #[error("{path}: {source}")]
    Unparsed {
        /// The file.
        path: PathBuf,
        /// Why.
        source: toml::de::Error,
    },
    /// Two checks share a name, and one's run would count as the other's.
    #[error("{path}: two checks are named {name}")]
    Twice {
        /// The file.
        path: PathBuf,
        /// The name.
        name: String,
    },
}

impl Check {
    /// The checks of the file at `path`.
    pub fn load(path: &Path) -> Result<Vec<Check>, ChecksFileError> {
        let text = fs::read_to_string(path).map_err(|source| ChecksFileError::Unread {
            path: path.to_owned(),
            source,
        })?;
        let file: ChecksFile = toml::from_str(&text).map_err(|source| ChecksFileError::Unparsed {
            path: path.to_owned(),
            source,
        })?;
        let mut names = HashSet::new();
        match file.check.iter().find(|check| !names.insert(&check.name)) {
            Some(check) => Err(ChecksFileError::Twice {
                path: path.to_owned(),
                name: check.name.clone(),
            }),
            None => Ok(file.check),
        }
    }
}

/// The duty over the company's checks.
pub struct Checks<R> {
    /// The checks.
    checks: Vec<Check>,
    /// The main checkout, which each runs in.
    main: PathBuf,
    /// What starts them.
    runner: R,
    /// Their environment.
    env: Env,
    /// What is heard of Docker; none where nobody keeps its machine.
    docker: Option<DockerHeard>,
    /// How long after the last pass the next check is due.
    next: Duration,
}

impl<R> Checks<R> {
    /// The duty that runs `checks` in the checkout `main` by `runner`, each with [`KEPT`] of `env`.
    pub fn new(checks: Vec<Check>, main: PathBuf, runner: R, mut env: Env) -> Checks<R> {
        env.0.retain(|name, _| KEPT.iter().any(|kept| name == kept));
        Checks {
            checks,
            main,
            runner,
            env,
            docker: None,
            next: RETRY,
        }
    }

    /// The duty with `docker` as what is heard of Docker. Without it, a check that needs Docker keeps to its pace alone.
    pub fn hearing(mut self, docker: Option<DockerHeard>) -> Checks<R> {
        self.docker = docker;
        self
    }

    /// Whether what `check` needs is there.
    fn met(&self, check: &Check) -> bool {
        match check.needs {
            Some(Needs::Docker) => self.docker.as_ref().is_none_or(DockerHeard::answers),
            None => true,
        }
    }
}

/// Why a check told nothing.
#[derive(Debug, thiserror::Error)]
enum CheckError {
    /// Its program is not there.
    #[error("{path}: {source}")]
    Missing {
        /// The program.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// Its program is a link, a folder or another thing that is no file: a link leads out of the reviewed folder.
    #[error("{} is no plain file", .0.display())]
    NoFile(PathBuf),
    /// It did not start, was stopped at its deadline, or ended with a failure.
    #[error(transparent)]
    Run(#[from] RunError),
}

impl<R: CommandRunner> Checks<R> {
    /// What `check` prints, cut to [`LONGEST`].
    fn run(&self, check: &Check) -> Result<String, CheckError> {
        let path = check.run.within(&self.main.join(PROGRAMS));
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_file() => {}
            Ok(_) => return Err(CheckError::NoFile(path)),
            Err(source) => return Err(CheckError::Missing { path, source }),
        }
        let command = Command::new([path.display().to_string()], DEADLINE)
            .cwd(&self.main)
            .env(self.env.clone());
        let done = self.runner.run(&command)?.checked()?;
        let printed = String::from_utf8_lossy(&done.stdout);
        let printed = printed.trim();
        Ok(match printed.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("{}\n… cut at {LONGEST} characters", &printed[..end]),
            None => printed.to_owned(),
        })
    }
}

/// When each check last ran, by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChecksTold(BTreeMap<String, Timestamp>);

impl<R: CommandRunner + Send + 'static> Duty for Checks<R> {
    const NAME: &'static str = "checks";
    type Told = ChecksTold;
    type Error = Infallible;

    fn every(&self, _: Timestamp) -> Duration {
        self.next
    }

    /// Docker's answer to a hold: a check that needs it may be due.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.docker.as_ref().and_then(DockerHeard::news))
    }

    /// A check that fails is logged and stays due, as does one that Docker left while it ran.
    fn pass(&mut self, told: &mut ChecksTold, now: Timestamp) -> Result<Vec<Tell>, Infallible> {
        told.0
            .retain(|name, _| self.checks.iter().any(|check| check.name == *name));
        let mut tells = Vec::new();
        let mut next = Duration::MAX;
        for check in &self.checks {
            let Every(every) = check.every;
            let since = told
                .0
                .get(&check.name)
                .map(|ran| Duration::try_from(now.duration_since(*ran)).unwrap_or_default());
            if let Some(left) = since
                .and_then(|since| every.checked_sub(since))
                .filter(|left| !left.is_zero())
            {
                next = next.min(left);
                continue;
            }
            if !self.met(check) && check.name.is_empty() {
                // The news of it brings the next pass.
                continue;
            }
            match self.run(check) {
                Ok(text) => {
                    // What it needs went while it ran: it stays due.
                    if self.met(check) || !check.name.is_empty() {
                        told.0.insert(check.name.clone(), now);
                        next = next.min(every);
                    }
                    if !text.is_empty() {
                        tells.push(Tell::notice(&check.to, text, Wake::Now));
                    }
                }
                Err(error) => {
                    next = next.min(RETRY);
                    tracing::warn!(check = %check.name, %error, "co daemon: a check failed");
                }
            }
        }
        self.next = next;
        Ok(tells)
    }
}
