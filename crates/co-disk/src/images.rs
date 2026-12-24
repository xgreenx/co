//! Docker's images that their registry holds too: a program that needs one again fetches the very same.

use std::io;
use std::time::Duration;

use co_core::{Command, CommandRunner, Done, Env, RunError};
use serde::Deserialize;

use crate::docker::TRIMMER;
use crate::look::{Kind, Stay, Thing};
use crate::users::{Users, UsersError};

/// How long one call may take: a registry far away answers slowly.
const DEADLINE: Duration = Duration::from_secs(120);

/// The images of a machine, and which of them may go.
pub(crate) struct Images<'a> {
    pub(crate) runner: &'a dyn CommandRunner,
    /// The repositories whose images may go.
    pub(crate) named: &'a [String],
}

/// An image, as `docker image inspect` prints it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Image {
    id: String,
    /// `<repository>@<digest>`, for one built here too.
    #[serde(default)]
    repo_digests: Vec<String>,
    pub(crate) size: u64,
}

impl Images<'_> {
    /// Sorts every image into `kind`. Docker is asked for nothing where the settings name none.
    pub(crate) fn sort(&self, kind: &mut Kind, users: &Result<Users, UsersError>) {
        if self.named.is_empty() {
            return;
        }
        let images = match self.all() {
            Ok(images) => images,
            Err(error) => {
                return kind.stays.push(Stay {
                    name: "Docker's images".to_owned(),
                    why: format!("they do not read: {error}"),
                });
            }
        };
        for image in images {
            let name = image.name().to_owned();
            match self.keeps(&image, users) {
                Some(why) => kind.stays.push(Stay { name, why }),
                None => kind.goes.push(Thing {
                    name,
                    bytes: image.size,
                }),
            }
        }
    }

    /// The image `name`; none once it is gone.
    pub(crate) fn find(&self, name: &str) -> io::Result<Option<Image>> {
        Ok(self.all()?.into_iter().find(|image| image.name() == name))
    }

    /// Why `image` stays.
    pub(crate) fn keeps(&self, image: &Image, users: &Result<Users, UsersError>) -> Option<String> {
        let repository = image.name().split_once('@').map(|(repository, _)| repository);
        if !repository.is_some_and(|repository| self.named.iter().any(|named| named == repository)) {
            return Some("the settings do not name it".to_owned());
        }
        if image.name() == TRIMMER {
            return Some("Docker's space is given back with it".to_owned());
        }
        match users {
            Ok(users) => users
                .images
                .contains(&image.id)
                .then(|| "a container was made from it".to_owned()),
            Err(error) => Some(format!("nobody knows who uses it: {error}")),
        }
    }

    /// Whether the registry of `image` holds it now.
    pub(crate) fn is_held(&self, image: &Image) -> bool {
        self.docker(&["manifest", "inspect", image.name()])
            .inspect_err(|error| tracing::warn!(image = image.name(), %error, "co disk: no registry confirms an image"))
            .is_ok()
    }

    /// Removes `image` and no other. Docker refuses while a container was made from it.
    pub(crate) fn remove(&self, image: &Image) -> Result<(), RunError> {
        self.docker(&["image", "rm", "--no-prune", &image.id]).map(|_| ())
    }

    fn all(&self) -> io::Result<Vec<Image>> {
        let printed = |args: &[&str]| self.docker(args).map_err(io::Error::other);
        let mut ids: Vec<String> = printed(&["image", "ls", "--quiet", "--no-trunc"])?
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        // One of several names is printed once for each.
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let asked = [&["image", "inspect", "--format", "{{json .}}"], ids.as_slice()].concat();
        let lines = printed(&asked)?;
        Ok(lines
            .lines()
            .filter(|line| !line.is_empty())
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?)
    }

    fn docker(&self, args: &[&str]) -> Result<String, RunError> {
        let argv = ["docker"].iter().chain(args).map(|word| (*word).to_owned());
        let command = Command::new(argv, DEADLINE).env(Env::current().real());
        let done = self.runner.run(&command).and_then(Done::checked)?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}

impl Image {
    /// What the owner reads and a registry is asked for: its repository and digest, or its id where it has none.
    pub(crate) fn name(&self) -> &str {
        self.repo_digests.first().unwrap_or(&self.id)
    }
}
