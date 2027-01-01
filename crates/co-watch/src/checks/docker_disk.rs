//! Whether Docker's disk is taken over a bar.

use std::fmt;

use co_core::company::OWNER;
use co_docker::{
    Kept,
    Space,
};
use serde::Deserialize;

/// How much of Docker's disk may be taken.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Figures")]
pub struct DockerDisk {
    /// In percent.
    percent: u8,
}

/// The figures as they are written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Figures {
    /// The size of the disk, which an earlier version was told. The disk itself tells it.
    #[serde(rename = "gb")]
    _gb: Option<f64>,
    percent: u8,
}

/// A bar that no disk has.
#[derive(Debug, thiserror::Error)]
#[error("a bar at {percent} %: it has to be from 1 to 100 %")]
pub struct NoBar {
    percent: u8,
}

impl TryFrom<Figures> for DockerDisk {
    type Error = NoBar;

    fn try_from(Figures { percent, .. }: Figures) -> Result<DockerDisk, NoBar> {
        match (1..=100).contains(&percent) {
            true => Ok(DockerDisk { percent }),
            false => Err(NoBar { percent }),
        }
    }
}

impl DockerDisk {
    /// Whether more of the disk is taken; not where `space` is just at the bar.
    pub(crate) fn is_passed(self, space: Space) -> bool {
        let taken = space.disk.0 - space.free.0;
        taken * 100.0 > f64::from(self.percent) * space.disk.0
    }
}

/// A disk over its bar.
pub(crate) struct Passed {
    pub(crate) bar: DockerDisk,
    pub(crate) space: Space,
    /// What Docker counts there.
    pub(crate) kept: Vec<Kept>,
}

impl fmt::Display for Passed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Passed {
            bar: DockerDisk { percent },
            space: Space { disk, free },
            kept,
        } = self;
        let kept: Vec<String> = kept
            .iter()
            .map(|kept| format!("{} {}", kept.kind.to_lowercase(), kept.size))
            .collect();
        write!(
            f,
            "Docker's disk has {free} GB free of {disk} GB: over {percent} % is taken. Docker counts, in GB, {}; what images \
             share counts for each of them. Full, the disk stops a database in the middle of a write, and every image \
             build. Remove a container you made yourself by its name, once its results are copied out. A volume, or \
             somebody else's container, goes only with {OWNER}'s yes.",
            kept.join(", ")
        )
    }
}
