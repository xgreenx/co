//! The disk space duty: tells the manager and a team lead that the disk fills up, with the work folders that took the
//! most in the last day. It deletes nothing.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    os::unix::fs::MetadataExt,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_sys::{
    Bytes,
    FreeSpace as _,
    OwnSpace as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// The duty's name.
pub const NAME: &str = "disk-space";
/// How far above the first mark the disk has to be before what was told is forgotten, so a disk that hovers at a mark is
/// told once.
const ROOMY: u64 = 5 * Bytes::GB;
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
    /// Under the first of [`Room`]'s marks.
    Low,
    /// Under the second.
    Lower,
    /// Under the third.
    Scarce,
    /// Under the last.
    Critical,
}

/// How much free disk co asks for: `[room]` of `checks.toml`, in GB of 10^9 bytes. A company without builds needs little,
/// so the defaults are small.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "RoomGb")]
pub struct Room {
    /// Under it `co update` keeps the binary that serves.
    update: u64,
    /// Under each the daemon tells that the disk fills up, from the first mark to the last.
    marks: [u64; 4],
}

/// [`Room`] as `checks.toml` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct RoomGb {
    update_gb: u64,
    marks_gb: [u64; 4],
}

/// The default of `update_gb`.
const UPDATE_GB: u64 = 2;
/// The default of `marks_gb`.
const MARKS_GB: [u64; 4] = [10, 5, 2, 1];

impl Default for RoomGb {
    fn default() -> RoomGb {
        RoomGb {
            update_gb: UPDATE_GB,
            marks_gb: MARKS_GB,
        }
    }
}

impl Default for Room {
    fn default() -> Room {
        Room {
            update: UPDATE_GB * Bytes::GB,
            marks: MARKS_GB.map(|gb| gb * Bytes::GB),
        }
    }
}

impl TryFrom<RoomGb> for Room {
    type Error = String;

    fn try_from(
        RoomGb {
            update_gb,
            marks_gb,
        }: RoomGb,
    ) -> Result<Room, String> {
        if !marks_gb.is_sorted_by(|first, next| first > next) || marks_gb[3] == 0 {
            return Err(format!(
                "`marks_gb` falls from mark to mark and ends above 0, not {marks_gb:?}"
            ));
        }
        Ok(Room {
            update: update_gb * Bytes::GB,
            marks: marks_gb.map(|gb| gb * Bytes::GB),
        })
    }
}

impl Room {
    /// The bytes under which `co update` keeps the binary that serves.
    pub fn update(&self) -> u64 {
        self.update
    }

    /// The bytes under which `mark` is reached.
    pub fn of(&self, mark: Mark) -> u64 {
        let [low, lower, scarce, critical] = self.marks;
        match mark {
            Mark::Low => low,
            Mark::Lower => lower,
            Mark::Scarce => scarce,
            Mark::Critical => critical,
        }
    }

    /// The mark `free` bytes are under; none while there is room.
    fn mark(&self, free: u64) -> Option<Mark> {
        [Mark::Critical, Mark::Scarce, Mark::Lower, Mark::Low]
            .into_iter()
            .find(|mark| free < self.of(*mark))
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
        self.0.free_space()
    }
}

/// The disk space duty over `disk`.
pub struct DiskSpace<D> {
    /// The disk.
    pub disk: D,
    /// The folder of the members' work folders.
    pub work: PathBuf,
    /// How much free disk is asked for.
    pub room: Room,
}

/// What the disk space duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskSpaceTold {
    /// The last mark told since the disk was roomy.
    #[serde(default)]
    pub mark: Option<Mark>,
}

impl<D: Disk> Duty for DiskSpace<D> {
    const NAME: &'static str = NAME;
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = DiskSpaceTold;
    type Error = io::Error;

    fn pass(
        &mut self,
        told: &mut DiskSpaceTold,
        now: Timestamp,
    ) -> io::Result<Vec<Tell>> {
        let free = self.disk.free()?;
        if free > self.room.of(Mark::Low) + ROOMY {
            told.mark = None;
        }
        let Some(mark) = self.room.mark(free).filter(|mark| Some(*mark) > told.mark)
        else {
            return Ok(Vec::new());
        };
        told.mark = Some(mark);
        let mut text = format!(
            "**The disk has {} free, under {}.**",
            Bytes(free),
            Bytes(self.room.of(mark))
        );
        let written = Written::since(&self.work, now - LATELY)?;
        let work = self.work.display();
        text += &match written.0.is_empty() {
            true => format!(
                " No folder of `{work}` took any in the last day, as far as this can tell:"
            ),
            false => {
                format!(" The folders of `{work}` that took the most in the last day:")
            }
        };
        text += " it looks at the files in folders that changed since then, so one written further in an unchanged \
                 folder is not counted, nor is what clones share.\n";
        for (folder, bytes) in written.largest(NAMED) {
            text += &format!("\n- `{}`: {}", folder.display(), Bytes(bytes));
        }
        Ok(Tell::leads(&text).into())
    }
}

/// The bytes on disk of the files written since a time, without those a clone shares, by their work folder:
/// `<member>/<folder>`, or `<member>` for the files beside its folders.
struct Written(BTreeMap<PathBuf, u64>);

/// A folder that the walk has not opened yet.
struct Unopened {
    /// The work folder it counts for.
    owner: PathBuf,
    path: PathBuf,
    /// Whether an entry came into it or left it since the time that counts.
    changed: bool,
}

impl Written {
    /// Of the files under `work`. A link is not followed, and a file with several names counts once. A folder that
    /// does not read, or goes while it is read, counts nothing. Blocks that a file shares with a clone count nowhere:
    /// they stay on the disk when one of the two goes. One folder is open at a time. A look at a file costs more than its
    /// name, so in a folder that did not change since then only the folders are looked at: a file written in place there
    /// counts nothing.
    fn since(work: &Path, since: Timestamp) -> io::Result<Written> {
        let mut written = Written(BTreeMap::new());
        let mut linked = BTreeSet::new();
        // A `work` that does not read is an error.
        fs::read_dir(work)?;
        let mut folders = vec![Unopened {
            owner: PathBuf::new(),
            path: work.to_path_buf(),
            changed: true,
        }];
        while let Some(Unopened {
            owner,
            path,
            changed,
        }) = folders.pop()
        {
            let Ok(entries) = fs::read_dir(path) else {
                continue
            };
            for entry in entries.flatten() {
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if !changed && !is_folder {
                    continue;
                }
                let Ok(found) = entry.metadata() else {
                    continue
                };
                let lately = found.mtime() >= since.as_second();
                if found.is_dir() {
                    let owner = match owner.components().count() {
                        0 | 1 => owner.join(entry.file_name()),
                        _ => owner.clone(),
                    };
                    folders.push(Unopened {
                        owner,
                        path: entry.path(),
                        changed: lately,
                    });
                } else if found.is_file()
                    && lately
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
