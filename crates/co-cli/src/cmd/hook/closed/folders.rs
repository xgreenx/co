//! The folders that a walk went into, kept for the next one: it opens again only those that changed.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs::{
        self,
        Metadata,
    },
    ops::Range,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Refusal,
    Replace as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};

use super::places::{
    Deep,
    Names,
    Places,
};

/// The tree, in the daemon's own folder.
const FILE: &str = "walked-folders.json";
/// How long before a walk a folder has to have changed last: one that changes as it is read may keep its time, since a
/// disk's clock goes in steps of up to a second.
const CALM: SignedDuration = SignedDuration::from_secs(2);

/// What a walk went by: one that goes by something else finds other places in the same folders.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Course {
    /// What the rules close at any depth.
    pub(crate) rules: Vec<Deep>,
    /// The folders closed with all that is in them.
    pub(crate) shut: Vec<String>,
    /// The names of the folders that it passed.
    pub(crate) passed: Vec<String>,
}

/// Which folder one is, by its disk and its number, how many links it has, and when a name in it, its rights or its place
/// last changed. No program sets that time, but macOS leaves it as it was where a whole folder is cloned in: that one
/// adds a link.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stand(u64, u64, u64, Timestamp);

impl Stand {
    /// How `stands` says; none for a time that is none.
    fn of(stands: &Metadata) -> Option<Stand> {
        let changed =
            Timestamp::new(stands.ctime(), i32::try_from(stands.ctime_nsec()).ok()?)
                .ok()?;
        Some(Stand(stands.dev(), stands.ino(), stands.nlink(), changed))
    }
}

/// A folder: its name, how it stood as it was read, and the first of its own folders in the tree with the one after
/// the last.
#[derive(Serialize, Deserialize)]
struct Folder(Box<str>, Option<Stand>, u32, u32);

impl Folder {
    fn named(name: &str) -> Folder {
        Folder(name.into(), None, 0, 0)
    }
}

/// The tree, each folder's own ones side by side.
#[derive(Serialize, Deserialize)]
pub(crate) struct Folders {
    /// When the walk began.
    #[serde(skip)]
    began: Timestamp,
    course: Course,
    /// The first holds those that the walk began in.
    folders: Vec<Folder>,
}

impl Folders {
    /// The tree of a walk that begins `now` in `starts`, and goes by `course`.
    pub(crate) fn begun(now: Timestamp, course: Course, starts: &[PathBuf]) -> Folders {
        let mut tree = Folders {
            began: now,
            course,
            folders: vec![Folder::named("")],
        };
        tree.put(
            0,
            None,
            starts
                .iter()
                .map(|start| start.to_string_lossy().into_owned()),
        );
        tree
    }

    /// Puts the folders `names` into the one at `at`, which stood as `stands` says, and says where they lie.
    pub(crate) fn put(
        &mut self,
        at: u32,
        stands: Option<&Metadata>,
        names: impl IntoIterator<Item = String>,
    ) -> Range<u32> {
        let from = self.len();
        self.folders
            .extend(names.into_iter().map(|name| Folder::named(&name)));
        let to = self.len();
        let calm = |stand: &Stand| self.began.duration_since(stand.3) > CALM;
        let stand = stands.and_then(Stand::of).filter(calm);
        if let Some(folder) = self.at_mut(at) {
            (folder.1, folder.2, folder.3) = (stand, from, to);
        }
        from..to
    }

    fn hash(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    /// How many folders it has.
    fn len(&self) -> u32 {
        u32::try_from(self.folders.len()).unwrap_or(u32::MAX)
    }

    fn at(&self, at: u32) -> Option<&Folder> {
        self.folders.get(usize::try_from(at).ok()?)
    }

    fn at_mut(&mut self, at: u32) -> Option<&mut Folder> {
        self.folders.get_mut(usize::try_from(at).ok()?)
    }

    /// Each folder in the one at `at`, by its name.
    fn below(&self, at: u32) -> impl Iterator<Item = (&str, u32)> {
        let below = self.at(at).map_or(0..0, |folder| folder.2..folder.3);
        below.filter_map(|at| Some((&*self.at(at)?.0, at)))
    }
}

/// What the last walk left: its list and its tree.
pub(crate) struct Last {
    folders: Folders,
    /// The names of the closed places, by the folder that they lie in.
    places: HashMap<PathBuf, Vec<OsString>>,
}

/// What the last walk knows of a folder.
pub(crate) struct Known<'l> {
    /// The names in it that its walk went into or that are closed; none where it changed since.
    pub(crate) names: Option<Names>,
    /// Where each folder in it lies in the last tree.
    pub(crate) below: HashMap<&'l str, u32>,
}

impl Last {
    /// What the last walk left in the daemon's folder `state`; none where the tree is not the one that its list names,
    /// or it went by something else than `course`.
    pub(crate) fn read(state: &Path, course: &Course) -> Option<Last> {
        let list = Places::left(state)?;
        let bytes = fs::read(state.join(FILE)).ok()?;
        if Folders::hash(&bytes) != list.tree {
            return None;
        }
        let folders: Folders = serde_json::from_slice(&bytes).ok()?;
        if folders.course != *course {
            return None;
        }
        let mut places: HashMap<PathBuf, Vec<OsString>> = HashMap::new();
        for path in list.paths() {
            if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
                places
                    .entry(folder.to_owned())
                    .or_default()
                    .push(name.to_owned());
            }
        }
        Some(Last { folders, places })
    }

    /// Where the folders that its walk began in lie in its tree.
    pub(crate) fn starts(&self) -> HashMap<&str, u32> {
        self.folders.below(0).collect()
    }

    /// What it knows of `path`, which lies at `at` in its tree and stands as `stands` says now.
    pub(crate) fn known(&self, path: &Path, at: u32, stands: &Metadata) -> Known<'_> {
        let below: HashMap<&str, u32> = self.folders.below(at).collect();
        let then = self.folders.at(at).and_then(|folder| folder.1);
        let same = then.is_some() && then == Stand::of(stands);
        let names = same.then(|| {
            let closed = self.places.get(path).into_iter().flatten();
            let closed = closed.filter(|name| {
                name.to_str().is_none_or(|name| !below.contains_key(name))
            });
            let folders = below.keys().map(|name| (OsString::from(name), true));
            folders
                .chain(closed.map(|name| (name.clone(), false)))
                .collect()
        });
        Known { names, below }
    }
}

/// What one walk found.
pub struct Walk {
    pub(crate) places: Places,
    pub(crate) folders: Folders,
    /// How many folders it opened.
    pub(crate) opened: usize,
}

impl Walk {
    /// Puts the tree and the list that names it in the daemon's folder `state`, for its owner alone.
    pub fn save(&mut self, state: &Path) -> Result<(), Refusal> {
        let file = state.join(FILE);
        let unsaved = |why: String| Refusal::new(format!("{}: {why}", file.display()));
        let bytes =
            serde_json::to_vec(&self.folders).map_err(|e| unsaved(e.to_string()))?;
        file.replace_with(&bytes)
            .map_err(|e| unsaved(e.to_string()))?;
        self.places.tree = Folders::hash(&bytes);
        self.places.save(state)
    }

    /// How many folders it went into, and how many of them it opened: the others had not changed.
    pub fn counts(&self) -> (usize, usize) {
        (self.folders.folders.len().saturating_sub(1), self.opened)
    }
}
