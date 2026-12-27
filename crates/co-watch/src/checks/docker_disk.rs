//! Whether what Docker keeps passes a share of its disk.

use std::fmt;

use co_core::company::OWNER;
use co_docker::{
    Kept,
    Size,
};
use serde::Deserialize;

/// The disk Docker keeps its data on, and how much of it may be taken.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Figures")]
pub struct DockerDisk {
    /// What its data can take: the disk less what the filesystem keeps for itself.
    disk: Size,
    /// The share that may be taken, in percent.
    percent: u8,
}

/// The figures as they are written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Figures {
    /// In GB of 10^9 bytes, as Docker counts.
    gb: f64,
    percent: u8,
}

/// Figures no disk has.
#[derive(Debug, thiserror::Error)]
#[error(
    "a disk of {gb} GB with a bar at {percent} %: the disk has to be over 0 GB and the bar from 1 to 100 %"
)]
pub struct NoDisk {
    gb: f64,
    percent: u8,
}

impl TryFrom<Figures> for DockerDisk {
    type Error = NoDisk;

    fn try_from(Figures { gb, percent }: Figures) -> Result<DockerDisk, NoDisk> {
        match gb.is_finite() && gb > 0.0 && (1..=100).contains(&percent) {
            true => Ok(DockerDisk {
                disk: Size(gb),
                percent,
            }),
            false => Err(NoDisk { gb, percent }),
        }
    }
}

/// What Docker keeps, over the bar of its disk.
pub(crate) struct Passed<'k> {
    bar: DockerDisk,
    kept: &'k [Kept],
    used: Size,
}

impl DockerDisk {
    /// What is over the bar; none where `kept` is at it or under.
    pub(crate) fn passed(self, kept: &[Kept]) -> Option<Passed<'_>> {
        let used: f64 = kept.iter().map(|kept| kept.size.0).sum();
        (used * 100.0 > f64::from(self.percent) * self.disk.0).then_some(Passed {
            bar: self,
            kept,
            used: Size(used),
        })
    }
}

impl fmt::Display for Passed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Passed {
            bar: DockerDisk { disk, percent },
            kept,
            used,
        } = self;
        let left = Size((disk.0 - used.0).max(0.0));
        let kept: Vec<String> = kept
            .iter()
            .map(|kept| format!("{} {}", kept.kind.to_lowercase(), kept.size))
            .collect();
        write!(
            f,
            "What Docker keeps adds up to {used} GB, over {percent} % of its {disk} GB disk: {}. By this count {left} GB are \
             left; it is Docker's own, not a look at the disk. Full, the disk stops a database in the middle of a write, \
             and every image build. Remove a container you made yourself by its name, once its results are copied out. A \
             volume, or somebody else's container, goes only with {OWNER}'s yes.",
            kept.join(", ")
        )
    }
}
