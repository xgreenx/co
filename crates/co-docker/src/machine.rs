//! The virtual machine itself: whether it runs, its start and its stop, each a call of `colima`.

use std::{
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
    Done,
    Env,
    Home,
    IfThere as _,
    RunError,
};
use serde::Deserialize;
use yaml_rust2::{
    ScanError,
    Yaml,
    YamlLoader,
};

use crate::rules::DockerRules;

/// The machine co starts; a stop ends each one that runs.
const PROFILE: &str = "default";

/// How long a look may take.
const LOOK: Duration = Duration::from_secs(30);

/// How long a start may take.
const START: Duration = Duration::from_secs(300);

/// How long a stop may take. Lima waits up to 3 min 10 s for the system within to end, then 3 min for its own process.
const STOP: Duration = Duration::from_secs(420);

/// How long a forced stop may take.
const FORCE: Duration = Duration::from_secs(60);

/// The files of lima's settings that it adds to every machine.
const ADDED: [&str; 2] = ["override.yaml", "default.yaml"];

/// The virtual machine Docker runs in.
pub struct Machine<'a> {
    /// What runs `colima`.
    pub runner: &'a dyn CommandRunner,
    /// The account's home, where colima keeps its files.
    pub home: &'a Home,
}

/// Why the machine did not do what was asked.
#[derive(Debug, thiserror::Error)]
pub enum MachineError {
    /// The call failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// `colima list` printed something else than its machines.
    #[error("`colima list` does not read: {0}")]
    Listed(#[from] serde_json::Error),
    /// Its own file does not read, so what a start would run is not known.
    #[error("{path} does not read: {error}")]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        error: io::Error,
    },
    /// Its own file is no YAML.
    #[error("{path} does not read: {error}")]
    Shape {
        /// The file.
        path: PathBuf,
        /// Why.
        error: ScanError,
    },
    /// Its own file names commands that a start would run.
    #[error(
        "{0} holds a `provision`, whose commands would run at the start: take it out"
    )]
    Provision(PathBuf),
    /// Its own file takes keys from elsewhere, so what a start would run is not known.
    #[error("{0} takes keys from another place by `<<`: write them out")]
    Merged(PathBuf),
    /// Its own file is not there, or names its folders in a way that does not read.
    #[error("{0} does not say which folders its containers can see")]
    Mounts(PathBuf),
    /// Lima adds this file to every start.
    #[error(
        "{0} is there, and lima adds its commands and folders to every start: take it away"
    )]
    Added(PathBuf),
}

/// One machine, as `colima list --json` prints it, one a line.
#[derive(Debug, Deserialize)]
struct Listed {
    name: String,
    #[serde(default)]
    status: Status,
}

/// What lima says of a machine.
#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
enum Status {
    Stopped,
    Uninitialized,
    /// It runs, or a part of it is left over.
    #[default]
    #[serde(other)]
    On,
}

impl Machine<'_> {
    /// The names of the machines that are not off.
    pub fn running(&self) -> Result<Vec<String>, MachineError> {
        let printed = self
            .colima(["list", "--json"].map(str::to_owned), LOOK)?
            .stdout;
        let machines =
            serde_json::Deserializer::from_slice(&printed).into_iter::<Listed>();
        let machines = machines.collect::<Result<Vec<_>, _>>()?;
        let on = machines
            .into_iter()
            .filter(|machine| machine.status == Status::On);
        Ok(on.map(|machine| machine.name).collect())
    }

    /// Starts it with the cores, the memory and the folders of `rules`, whatever its own file says of them.
    pub fn start(&self, rules: &DockerRules) -> Result<(), MachineError> {
        self.runs_nothing()?;
        // Without its own file it would take one that the account keeps as a template.
        let mut argv = ["start", "--profile", PROFILE, "--template=false"]
            .map(str::to_owned)
            .to_vec();
        argv.extend(["--cpus".to_owned(), rules.cores.to_string()]);
        argv.extend(["--memory".to_owned(), rules.memory_gib.to_string()]);
        // Without a folder named here it sees the whole home, and may write to it.
        if rules.mounts.is_empty() {
            argv.extend(["--mount", "none"].map(str::to_owned));
        }
        for mount in &rules.mounts {
            let path = self.home.path().join(mount.path.as_path());
            let writable = if mount.writable { ":w" } else { "" };
            argv.extend([
                "--mount".to_owned(),
                format!("{}{writable}", path.display()),
            ]);
        }
        self.colima(argv, START)?;
        Ok(())
    }

    /// Stops the machine `name`, the system within it first.
    pub fn stop(&self, name: &str) -> Result<(), MachineError> {
        self.colima(["stop", "--profile", name].map(str::to_owned), STOP)?;
        Ok(())
    }

    /// Ends the machine `name` without waiting for the system within it.
    pub fn force(&self, name: &str) -> Result<(), MachineError> {
        self.colima(
            ["stop", "--force", "--profile", name].map(str::to_owned),
            FORCE,
        )?;
        Ok(())
    }

    /// The folder in which Docker's socket appears and goes.
    pub fn folder(&self) -> PathBuf {
        self.home.path().join(".colima").join(PROFILE)
    }

    /// Docker's socket, there while the machine runs.
    pub fn socket(&self) -> PathBuf {
        self.folder().join("docker.sock")
    }

    /// Its own file and what it says, once nothing else has a say in a start; none before the first one.
    fn own(&self) -> Result<Option<(PathBuf, Vec<Yaml>)>, MachineError> {
        for name in ADDED {
            let path = self.home.path().join(".colima/_lima/_config").join(name);
            match fs::symlink_metadata(&path).if_there() {
                Ok(None) => {}
                Ok(Some(_)) => return Err(MachineError::Added(path)),
                Err(error) => return Err(MachineError::Unread { path, error }),
            }
        }
        let path = self.folder().join("colima.yaml");
        let text = match fs::read_to_string(&path).if_there() {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(None),
            Err(error) => return Err(MachineError::Unread { path, error }),
        };
        let documents = match YamlLoader::load_from_str(&text) {
            Ok(documents) => documents,
            Err(error) => return Err(MachineError::Shape { path, error }),
        };
        if documents
            .iter()
            .any(|document| !document["<<"].is_badvalue())
        {
            return Err(MachineError::Merged(path));
        }
        Ok(Some((path, documents)))
    }

    /// The folders of this computer in its own file: those of its last start, and of the next one that names none.
    pub fn mounted(&self) -> Result<Vec<PathBuf>, MachineError> {
        let Some((path, documents)) = self.own()? else {
            return Err(MachineError::Mounts(self.folder().join("colima.yaml")));
        };
        let home = self.home.path();
        let mounts = match documents.as_slice() {
            [document] => &document["mounts"],
            _ => &Yaml::BadValue,
        };
        let folder = |mount: &Yaml| {
            let folder = Path::new(mount["location"].as_str()?);
            match folder.strip_prefix("~") {
                Ok(below) => Some(home.join(below)),
                Err(_) => folder.is_absolute().then(|| folder.to_owned()),
            }
        };
        let folders = match mounts {
            Yaml::Null => Some(Vec::new()),
            // To colima an empty list is the whole home.
            Yaml::Array(mounts) if mounts.is_empty() => Some(vec![home.to_owned()]),
            Yaml::Array(mounts) => mounts.iter().map(folder).collect(),
            _ => None,
        };
        folders.ok_or(MachineError::Mounts(path))
    }

    /// Refused while a file could name commands for its start.
    fn runs_nothing(&self) -> Result<(), MachineError> {
        let Some((path, documents)) = self.own()? else {
            return Ok(());
        };
        let none = documents
            .iter()
            .all(|document| match &document["provision"] {
                Yaml::BadValue | Yaml::Null => true,
                Yaml::Array(commands) => commands.is_empty(),
                _ => false,
            });
        match none {
            true => Ok(()),
            false => Err(MachineError::Provision(path)),
        }
    }

    /// What `colima` with `args` did. It tells how far it came first and the cause last, so an error holds its last
    /// line and the log all of them.
    fn colima(
        &self,
        args: impl IntoIterator<Item = String>,
        deadline: Duration,
    ) -> Result<Done, RunError> {
        let argv = ["colima".to_owned()].into_iter().chain(args);
        let command = Command::new(argv, deadline).env(Env::current().real());
        let done = self.runner.run(&command).and_then(Done::checked);
        done.map_err(|error| match error {
            RunError::Failed {
                program,
                code,
                stderr,
            } => {
                tracing::warn!(?code, %stderr, "docker: colima failed");
                let cause = stderr.lines().rfind(|line| !line.trim().is_empty());
                RunError::Failed {
                    program,
                    code,
                    stderr: cause.unwrap_or_default().to_owned(),
                }
            }
            other => other,
        })
    }
}
