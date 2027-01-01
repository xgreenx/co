//! Docker as the machine serves it: the containers that run and their end, and the kernel below them.

use std::time::Duration;

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::{
    disk::{
        NoImage,
        NoSize,
    },
    machine::Machine,
};

/// How long a look may take.
pub(crate) const LOOK: Duration = Duration::from_secs(30);

/// How long a container has to close, in seconds, before Docker ends it.
const CLOSE: &str = "60";

/// How long the stop of all of them may take: they close side by side.
const STOP: Duration = Duration::from_secs(120);

/// A folder that is empty, or missing, on every system: Docker's settings, so no credential helper of the account runs.
const NO_SETTINGS: &str = "/var/empty";

/// Docker, as `docker` reaches it.
pub struct Docker<'a> {
    runner: &'a dyn CommandRunner,
    /// The words before the verb.
    program: Vec<String>,
}

impl<'a> Docker<'a> {
    /// The Docker the account's own settings name.
    pub fn of_account(runner: &'a dyn CommandRunner) -> Docker<'a> {
        Docker {
            runner,
            program: vec!["docker".to_owned()],
        }
    }

    /// The Docker in `machine`, by the path of its socket: no context, variable or setting of the account has a say.
    pub fn of_machine(machine: &Machine<'a>) -> Docker<'a> {
        let socket = format!("unix://{}", machine.socket().display());
        let words = ["docker", "--config", NO_SETTINGS, "--host", &socket];
        Docker {
            runner: machine.runner,
            program: words.map(str::to_owned).to_vec(),
        }
    }
}

/// A container that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    /// Its name.
    pub name: String,
    /// When it last started.
    pub started: Timestamp,
}

/// Why Docker did not describe what it holds.
#[derive(Debug, thiserror::Error)]
pub enum DockerError {
    /// The call failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// Its answer does not read.
    #[error("Docker's answer does not read: {0}")]
    Unread(#[from] serde_json::Error),
    /// A size in it does not.
    #[error("Docker's answer does not read: {0}")]
    Unsized(#[from] NoSize),
    /// The image that its disk is looked at from is not here.
    #[error(transparent)]
    NoImage(#[from] NoImage),
}

/// A container, as `docker inspect` prints it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Inspected {
    name: String,
    state: State,
}

/// Its state there.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    started_at: Timestamp,
}

impl From<Inspected> for Container {
    fn from(inspected: Inspected) -> Container {
        Container {
            name: inspected.name.trim_start_matches('/').to_owned(),
            started: inspected.state.started_at,
        }
    }
}

impl Docker<'_> {
    /// The ids of the containers that run. It fails where Docker does not answer.
    pub fn running(&self) -> Result<Vec<String>, RunError> {
        let printed = self
            .of_each(["ps", "--quiet", "--no-trunc"], &[], LOOK)?
            .stdout;
        let printed = String::from_utf8_lossy(&printed);
        Ok(printed.split_whitespace().map(str::to_owned).collect())
    }

    /// The release of the kernel it runs on.
    pub fn kernel(&self) -> Result<String, RunError> {
        let printed = self
            .call(["info", "--format", "{{.KernelVersion}}"], LOOK)?
            .stdout;
        Ok(String::from_utf8_lossy(&printed).trim().to_owned())
    }

    /// The containers of `ids`. It fails as a whole where one of them is gone.
    pub fn described(&self, ids: &[String]) -> Result<Vec<Container>, DockerError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let inspected = self.of_each(["container", "inspect"], ids, LOOK)?.stdout;
        let inspected: Vec<Inspected> = serde_json::from_slice(&inspected)?;
        Ok(inspected.into_iter().map(Container::from).collect())
    }

    /// Asks the containers of `ids` to end, all in one call; one that has not after a minute is ended.
    pub fn stop(&self, ids: &[String]) -> Result<(), RunError> {
        if ids.is_empty() {
            return Ok(());
        }
        self.of_each(["stop", "-t", CLOSE], ids, STOP)?;
        Ok(())
    }

    /// Runs `docker` with `args`, given up on after `deadline`.
    pub fn call(
        &self,
        args: impl IntoIterator<Item = impl Into<String>>,
        deadline: Duration,
    ) -> Result<Done, RunError> {
        let argv = self
            .program
            .iter()
            .cloned()
            .chain(args.into_iter().map(Into::into));
        let command = Command::new(argv, deadline).env(Env::current().real());
        self.runner.run(&command).and_then(Done::checked)
    }

    fn of_each<const N: usize>(
        &self,
        verb: [&str; N],
        ids: &[String],
        within: Duration,
    ) -> Result<Done, RunError> {
        self.call(
            verb.map(str::to_owned)
                .into_iter()
                .chain(ids.iter().cloned()),
            within,
        )
    }
}
