//! Docker's images that their registry holds too: a program that needs one again fetches the very same.

use std::{
    collections::BTreeMap,
    io,
    str::FromStr,
    time::Duration,
};

use co_core::{
    CommandRunner,
    RunError,
};
use serde::Deserialize;

use crate::{
    look::{
        Kind,
        Stay,
        Thing,
    },
    users::{
        Users,
        UsersError,
    },
};
use co_docker::{
    Docker,
    TRIMMER,
};

/// How long one call may take: a registry far away answers slowly.
const DEADLINE: Duration = Duration::from_secs(120);

/// The images of a machine, and which of them may go.
pub(crate) struct Images<'a> {
    pub(crate) runner: &'a dyn CommandRunner,
    /// The repositories whose images may go.
    pub(crate) named: &'a [String],
}

/// An image, as `docker image inspect` prints it. Its size there is that of the download.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Inspected {
    id: String,
    /// `<repository>@<digest>`, for one built here too.
    #[serde(default)]
    repo_digests: Vec<String>,
}

/// An image.
pub(crate) struct Image {
    id: String,
    /// What the owner reads and a registry is asked for: its repository and digest, or its id where it has none.
    pub(crate) name: String,
    /// The bytes it takes, those of the layers it shares with others too.
    pub(crate) size: u64,
}

/// Bytes as Docker prints them, such as `3.61GB`.
struct Printed(u64);

/// A size that does not read.
#[derive(Debug, thiserror::Error)]
#[error("{0:?} is no size")]
struct NoSize(String);

impl FromStr for Printed {
    type Err = NoSize;

    fn from_str(text: &str) -> Result<Printed, NoSize> {
        const UNITS: [(&str, u64); 5] = [
            ("TB", 1_000_000_000_000),
            ("GB", 1_000_000_000),
            ("MB", 1_000_000),
            ("kB", 1000),
            ("B", 1),
        ];
        let read = || {
            let (number, unit) = UNITS
                .iter()
                .find_map(|(name, unit)| Some((text.strip_suffix(name)?, unit)))?;
            let (whole, part) = number.split_once('.').unwrap_or((number, ""));
            let digits: u64 = format!("{whole}{part}").parse().ok()?;
            let scale = 10_u64.checked_pow(part.len().try_into().ok()?)?;
            Some(digits.checked_mul(*unit)? / scale)
        };
        read().map(Printed).ok_or_else(|| NoSize(text.to_owned()))
    }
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
            let name = image.name.clone();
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
        Ok(self.all()?.into_iter().find(|image| image.name == name))
    }

    /// Why `image` stays.
    pub(crate) fn keeps(
        &self,
        image: &Image,
        users: &Result<Users, UsersError>,
    ) -> Option<String> {
        let repository = image.name.split_once('@').map(|(repository, _)| repository);
        if !repository
            .is_some_and(|repository| self.named.iter().any(|named| named == repository))
        {
            return Some("we don't know what it is, so it stays".to_owned());
        }
        if image.name == TRIMMER {
            return Some("the clean-up itself needs it".to_owned());
        }
        match users {
            Ok(users) if users.docker_off => {
                Some("we can't tell who uses it while Docker is off".to_owned())
            }
            Ok(users) => users
                .containers
                .iter()
                .find(|container| container.image == image.id)
                .map(|container| {
                    format!("the container {} was made from it", container.name)
                }),
            Err(error) => Some(format!("we can't tell who uses it: {error}")),
        }
    }

    /// Whether the registry of `image` holds it now.
    pub(crate) fn is_held(&self, image: &Image) -> bool {
        self.docker(&["manifest", "inspect", &image.name])
            .inspect_err(|error| tracing::warn!(image = image.name, %error, "co disk: no registry confirms an image"))
            .is_ok()
    }

    /// Removes `image` and no other. Docker refuses while a container was made from it.
    pub(crate) fn remove(&self, image: &Image) -> Result<(), RunError> {
        self.docker(&["image", "rm", "--no-prune", &image.id])
            .map(|_| ())
    }

    fn all(&self) -> io::Result<Vec<Image>> {
        let printed = |args: &[&str]| self.docker(args).map_err(io::Error::other);
        // One of several names is printed once for each.
        let mut sizes = BTreeMap::new();
        for line in
            printed(&["image", "ls", "--no-trunc", "--format", "{{.ID}} {{.Size}}"])?
                .lines()
        {
            let (id, size) = line.split_once(' ').unwrap_or((line, ""));
            let Printed(size) = size.trim().parse().map_err(io::Error::other)?;
            sizes.insert(id.to_owned(), size);
        }
        if sizes.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = sizes.keys().map(String::as_str).collect();
        let lines = printed(
            &[
                &["image", "inspect", "--format", "{{json .}}"],
                ids.as_slice(),
            ]
            .concat(),
        )?;
        let mut images = Vec::new();
        for line in lines.lines().filter(|line| !line.is_empty()) {
            let Inspected { id, repo_digests } = serde_json::from_str(line)?;
            let size = sizes.get(&id).copied();
            // Docker's older store gives one image several digests.
            let trimmer = repo_digests.iter().find(|name| *name == TRIMMER);
            let name = trimmer.or(repo_digests.first()).unwrap_or(&id).clone();
            images.push(Image {
                name,
                size: size.ok_or_else(|| {
                    io::Error::other(format!("Docker names no size of {id}"))
                })?,
                id,
            });
        }
        Ok(images)
    }

    fn docker(&self, args: &[&str]) -> Result<String, RunError> {
        let done =
            Docker::of_account(self.runner).call(args.iter().copied(), DEADLINE)?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
