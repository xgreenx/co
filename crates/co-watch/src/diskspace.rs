//! The disk space duty: tells the manager and a team lead that the disk fills up, with the work folders that took the
//! most in the last day. It deletes nothing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use co_core::{MANAGER, TEAM_LEAD};
use co_messages::messages::record::Wake;
use co_sys::OwnSpace as _;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, Tell};

/// One GiB, the unit `df -g` counts in.
const GIB: u64 = 1 << 30;
/// How much is free once what was told is forgotten, so a disk that hovers at a mark is told once.
const ROOMY: u64 = 55 * GIB;
/// How long after a pass the next one looks.
const EVERY: Duration = Duration::from_secs(300);
/// How far back a folder's writes count.
const LATELY: SignedDuration = SignedDuration::from_hours(24);
/// How many folders a message names.
const NAMED: usize = 5;
/// The size a block of a file's `st_blocks` counts.
const BLOCK: u64 = 512;

/// How little is free when a message goes out, from the first to the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// Under 50 GiB.
    Low,
    /// Under 45 GiB.
    Lower,
}

impl Mark {
    /// The mark `free` bytes are under; none while there is room.
    fn of(free: u64) -> Option<Mark> {
        [Mark::Lower, Mark::Low].into_iter().find(|mark| free < mark.bytes())
    }

    /// The bytes under which it is reached.
    pub fn bytes(self) -> u64 {
        match self {
            Mark::Low => 50 * GIB,
            Mark::Lower => 45 * GIB,
        }
    }
}

/// Where the free space of a disk is read.
pub trait Disk: Send + 'static {
    /// The bytes free for this user.
    fn free(&self) -> io::Result<u64>;
}

/// The disk that holds a folder.
pub struct DiskOf(pub PathBuf);

impl Disk for DiskOf {
    fn free(&self) -> io::Result<u64> {
        let disk = rustix::fs::statvfs(&self.0)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
    }
}

/// The disk space duty over `disk`.
pub struct DiskSpace<D> {
    /// The disk.
    pub disk: D,
    /// The folder of the members' work folders.
    pub work: PathBuf,
}

/// What the disk space duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskSpaceTold {
    /// The last mark told since the disk was roomy.
    #[serde(default)]
    pub mark: Option<Mark>,
}

impl<D: Disk> Duty for DiskSpace<D> {
    const NAME: &'static str = "disk-space";

    type Told = DiskSpaceTold;
    type Error = io::Error;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn pass(&mut self, told: &mut DiskSpaceTold, now: Timestamp) -> io::Result<Vec<Tell>> {
        let free = self.disk.free()?;
        if free > ROOMY {
            told.mark = None;
        }
        let Some(mark) = Mark::of(free).filter(|mark| Some(*mark) > told.mark) else {
            return Ok(Vec::new());
        };
        told.mark = Some(mark);
        let mut text = format!(
            "**The disk has {} free, under {}.** Nothing is deleted.",
            Size(free),
            Size(mark.bytes())
        );
        let written = Written::since(&self.work, now - LATELY)?;
        if !written.0.is_empty() {
            let work = self.work.display();
            text +=
                &format!(" The folders of `{work}` that took the most in the last day, without what clones share:\n");
        }
        for (folder, bytes) in written.largest(NAMED) {
            text += &format!("\n- `{}`: {}", folder.display(), Size(bytes));
        }
        Ok([MANAGER, TEAM_LEAD]
            .map(|address| Tell::notice(address, &text, Wake::Now))
            .into())
    }
}

/// A size in GiB, which `df -g` and the members call GB.
struct Size(u64);

impl Display for Size {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1} GB", self.0 as f64 / GIB as f64)
    }
}

/// The bytes on disk of the files written since a time, without those a clone shares, by their work folder:
/// `<member>/<folder>`, or `<member>` for the files beside its folders.
struct Written(BTreeMap<PathBuf, u64>);

impl Written {
    /// Of the files under `work`. A link is not followed, and a file with several names counts once. A folder that
    /// does not read, or goes while it is read, counts nothing. Blocks that a file shares with a clone count nowhere:
    /// they stay on the disk when one of the two goes. One folder is open at a time.
    fn since(work: &Path, since: Timestamp) -> io::Result<Written> {
        let mut written = Written(BTreeMap::new());
        let mut linked = BTreeSet::new();
        // A `work` that does not read is an error.
        fs::read_dir(work)?;
        let mut folders = vec![(PathBuf::new(), work.to_path_buf())];
        while let Some((owner, folder)) = folders.pop() {
            let Ok(entries) = fs::read_dir(folder) else { continue };
            for entry in entries.flatten() {
                let Ok(found) = entry.metadata() else { continue };
                if found.is_dir() {
                    let owner = match owner.components().count() {
                        0 | 1 => owner.join(entry.file_name()),
                        _ => owner.clone(),
                    };
                    folders.push((owner, entry.path()));
                } else if found.is_file()
                    && found.mtime() >= since.as_second()
                    && (found.nlink() == 1 || linked.insert((found.dev(), found.ino())))
                {
                    let own = entry.path().own_space().unwrap_or(found.blocks() * BLOCK);
                    if own > 0 {
                        *written.0.entry(owner.clone()).or_default() += own;
                    }
                }
            }
        }
        Ok(written)
    }

    /// The `count` largest, the largest first.
    fn largest(self, count: usize) -> Vec<(PathBuf, u64)> {
        let mut folders: Vec<_> = self.0.into_iter().collect();
        folders.sort_by_key(|(_, bytes)| Reverse(*bytes));
        folders.truncate(count);
        folders
    }
}
