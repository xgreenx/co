//! A run that no press began: when one does, what goes in it, and what it came to.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        Metadata,
    },
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    GitDir,
    IfThere as _,
    Refusal,
};
use co_sys::Bytes;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Deserialize;

use crate::{
    log::{
        Gone,
        Ran,
    },
    look::KindName,
};

/// The files of a clone's git folder that git writes as somebody works in the clone.
pub(crate) const WORKED: [&str; 2] = ["index", "HEAD"];

/// `[by_itself]` of `disk.toml`: when a run begins without a press, and what goes in it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct ByItself {
    below: u64,
    kinds: BTreeSet<KindName>,
    unused: SignedDuration,
}

/// [`ByItself`] as the settings write it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    /// It begins under so many GB free, of 10^9 bytes.
    below_gb: u64,
    /// The kinds that go.
    kinds: BTreeSet<KindName>,
    /// How long nobody used what goes.
    unused: SignedDuration,
}

impl TryFrom<Written> for ByItself {
    type Error = String;

    fn try_from(
        Written {
            below_gb,
            kinds,
            unused,
        }: Written,
    ) -> Result<ByItself, String> {
        if kinds.contains(&KindName::Images) {
            return Err(
                "`kinds` of `[by_itself]` names `images`, which go at a press alone"
                    .to_owned(),
            );
        }
        if kinds.contains(&KindName::Folders) {
            return Err(
                "`kinds` of `[by_itself]` names `folders`, for which `[finished]` is"
                    .to_owned(),
            );
        }
        if !unused.is_positive() {
            return Err("`unused` of `[by_itself]` is a time above 0".to_owned());
        }
        Ok(ByItself {
            below: below_gb * Bytes::GB,
            kinds,
            unused,
        })
    }
}

impl ByItself {
    /// The free bytes under which a run begins.
    pub fn below(&self) -> u64 {
        self.below
    }
}

/// What holds a thing back from a run that no press began.
pub struct Unpressed<'a> {
    /// The settings.
    pub rules: &'a ByItself,
    /// The time.
    pub now: Timestamp,
    /// Whether no command of a member may remove a path.
    pub closed: &'a dyn Fn(&Path) -> bool,
}

impl Unpressed<'_> {
    /// Whether things of `kind` go.
    pub(crate) fn takes(&self, kind: KindName) -> bool {
        self.rules.kinds.contains(&kind)
    }

    /// Why `paths` stay, of the clone at `top` where they stand in one: somebody used them lately, or a member may not
    /// remove one of them.
    pub(crate) fn keeps(
        &self,
        paths: &[PathBuf],
        top: Option<&Path>,
    ) -> io::Result<Option<String>> {
        if let Some(git) = top.and_then(GitDir::of) {
            for file in WORKED {
                let held = fs::symlink_metadata(git.own().join(file)).if_there()?;
                if held.is_some_and(|held| self.is_new(&held)) {
                    return Ok(Some("somebody worked in its clone lately".to_owned()));
                }
            }
        }
        let mut left = paths.to_vec();
        while let Some(path) = left.pop() {
            let Some(held) = fs::symlink_metadata(&path).if_there()? else {
                continue;
            };
            if (self.closed)(&path) {
                return Ok(Some("no member may delete all that is in it".to_owned()));
            }
            if self.is_new(&held) {
                return Ok(Some("it was written to lately".to_owned()));
            }
            if held.is_dir() {
                for entry in fs::read_dir(&path).if_there()?.into_iter().flatten() {
                    left.push(entry?.path());
                }
            }
        }
        Ok(None)
    }

    /// Whether what `held` tells of came or changed within the time that counts as lately. A package keeps the times that
    /// its files had elsewhere, and the disk alone knows when each came here. macOS writes down no read.
    fn is_new(&self, held: &Metadata) -> bool {
        held.mtime().max(held.ctime()) > (self.now - self.rules.unused).as_second()
    }
}

/// Whether no command of a member may remove a path.
pub type IsClosed = Box<dyn Fn(&Path) -> bool>;

/// Says which paths no command of a member may remove.
pub trait Closes: Send + Sync {
    /// What says so of one path, by the settings that stand now.
    fn closed(&self) -> Result<IsClosed, Refusal>;
}

/// Frees the disk without a press.
pub trait FreesItself: Send + Sync {
    /// The free bytes under which it does; none where the settings have it wait for a press.
    fn below(&self) -> Result<Option<u64>, Refusal>;

    /// Begins a run, and answers when. None while a look or a run goes on, or the owner's stop stands.
    fn begin(&self) -> Result<Option<At>, Refusal>;

    /// What the run that began at `began` came to. It goes on until the look after it ended.
    fn came_to(&self, began: At) -> Result<CameTo, Refusal>;

    /// What a press could free by the last look, each kind of which something would go; none where that look failed.
    fn by_press(&self) -> Option<Vec<Gone>>;
}

/// What a run came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameTo {
    /// It goes on.
    GoesOn,
    /// Nothing went and no keep path was missing.
    Nothing,
    /// Something went or a keep path was missing. A run without an end was cut off.
    Went(Ran),
    /// It stopped, for this reason.
    Failed(String),
}
