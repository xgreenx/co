//! The containers that tests left in the machine's Docker: listed by a label, looked at, and removed one by one, each by
//! its id. Nothing here names a volume, and a container's own volumes stay where it goes.

use std::{
    collections::BTreeMap,
    fmt,
    str::FromStr,
};

use co_core::RunError;
use serde::Deserialize;

use crate::{
    containers::{
        Docker,
        DockerError,
        LOOK,
    },
    machine::Machine,
};

/// The labels of a member's containers, `[container]` of `shell.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    /// The one that names the task whose test a container is.
    pub test_of: String,
    /// The one of a container that stays, with why.
    pub keep: String,
    /// The one that names the member that started it; none where the file names none.
    pub member: Option<String>,
}

/// A container's whole id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerId(String);

/// Text that is no whole id of a container.
#[derive(Debug, thiserror::Error)]
#[error("Docker lists a container by {0:?}, which is no id")]
pub struct NoContainerId(String);

impl FromStr for ContainerId {
    type Err = NoContainerId;

    fn from_str(text: &str) -> Result<ContainerId, NoContainerId> {
        let whole = text.len() == 64
            && text
                .bytes()
                .all(|sign| matches!(sign, b'0'..=b'9' | b'a'..=b'f'));
        match whole {
            true => Ok(ContainerId(text.to_owned())),
            false => Err(NoContainerId(text.to_owned())),
        }
    }
}

/// Why the containers were not listed.
#[derive(Debug, thiserror::Error)]
pub enum LeftoversError {
    /// Docker did not answer.
    #[error(transparent)]
    Run(#[from] RunError),
    /// Its answer about one does not read.
    #[error(transparent)]
    Docker(#[from] DockerError),
    /// It listed something else than containers.
    #[error(transparent)]
    Listed(#[from] NoContainerId),
}

/// Whose label a container wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// Its own.
    Own,
    /// That of the image it was made from, so every container of that image wears it.
    OfImage,
    /// Nobody can tell, since the image is gone.
    Untold,
}

/// A stopped container that a test may have left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leftover {
    /// Its name.
    pub name: String,
    /// The image it was made from, as whoever made it named it.
    pub image: String,
    /// What its label names.
    pub task: String,
    /// Whose label that is.
    pub label: Label,
}

impl fmt::Display for Leftover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Leftover {
            name, image, task, ..
        } = self;
        write!(f, "the container {name} ({image}) of {task}")
    }
}

/// A container, as `docker container inspect` prints it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Container {
    name: String,
    /// The id of its image.
    image: String,
    state: State,
    config: Config,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Config {
    #[serde(default)]
    image: String,
    labels: Option<BTreeMap<String, String>>,
}

/// An image, as `docker image inspect` prints it.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Image {
    config: Option<Config>,
}

/// The containers with a label of [`Labels`], in the Docker of the machine.
pub struct Leftovers<'a> {
    docker: Docker<'a>,
    labels: &'a Labels,
}

impl<'a> Leftovers<'a> {
    /// Those in `machine`.
    pub fn of_machine(machine: &Machine<'a>, labels: &'a Labels) -> Leftovers<'a> {
        Leftovers {
            docker: Docker::of_machine(machine),
            labels,
        }
    }

    /// The ids of the containers that name a task, those that run too.
    pub fn ids(&self) -> Result<Vec<ContainerId>, LeftoversError> {
        let label = format!("label={}", self.labels.test_of);
        let args = ["ps", "--all", "--quiet", "--no-trunc", "--filter", &label];
        let printed = self.docker.call(args, LOOK)?.stdout;
        let printed = String::from_utf8_lossy(&printed);
        printed
            .split_whitespace()
            .map(|id| Ok(id.parse()?))
            .collect()
    }

    /// The container `id` as it is now; none where it is gone, runs, is to stay or names no task.
    pub fn look(&self, id: &ContainerId) -> Result<Option<Leftover>, LeftoversError> {
        let Some(container) = self.inspected::<Container>("container", &id.0)? else {
            return Ok(None);
        };
        let labels = container.config.labels.unwrap_or_default();
        let stopped =
            ["created", "exited", "dead"].contains(&container.state.status.as_str());
        let Some(task) = labels.get(&self.labels.test_of) else {
            return Ok(None);
        };
        if !stopped || labels.contains_key(&self.labels.keep) {
            return Ok(None);
        }
        let label = match self.inspected::<Image>("image", &container.image)? {
            None => Label::Untold,
            Some(image) => {
                let labels = image
                    .config
                    .and_then(|config| config.labels)
                    .unwrap_or_default();
                match labels.contains_key(&self.labels.test_of) {
                    true => Label::OfImage,
                    false => Label::Own,
                }
            }
        };
        Ok(Some(Leftover {
            name: container.name.trim_start_matches('/').to_owned(),
            image: container.config.image,
            task: task.clone(),
            label,
        }))
    }

    /// Removes the container `id`. Docker refuses one that runs, and leaves its volumes.
    pub fn remove(&self, id: &ContainerId) -> Result<(), RunError> {
        self.docker.call(["container", "rm", &id.0], LOOK)?;
        Ok(())
    }

    /// What Docker says of the one thing `name` of `kind`; none where it has no such thing.
    fn inspected<T: for<'de> Deserialize<'de>>(
        &self,
        kind: &str,
        name: &str,
    ) -> Result<Option<T>, LeftoversError> {
        let done = match self.docker.call([kind, "inspect", "--", name], LOOK) {
            Ok(done) => done,
            // A Docker that still answers has no such thing.
            Err(error) => {
                return self.docker.kernel().map(|_| None).map_err(|_| error.into())
            }
        };
        let mut found: Vec<T> =
            serde_json::from_slice(&done.stdout).map_err(DockerError::from)?;
        Ok(found.pop())
    }
}
