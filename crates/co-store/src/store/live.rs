//! The company's own store folder, told by its device and inode whatever path names it, so a copy of the store can
//! keep its writes out of it.

use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{
        self,
        Component,
        Path,
    },
};

/// The company's live store, the main checkout's `.tasks`, as the disk knows its folder: a link, another spelling or
/// a different letter case names the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveStore {
    device: u64,
    inode: u64,
}

impl LiveStore {
    /// The live store whose folder is `folder`; none when nothing is there.
    pub fn at(folder: &Path) -> Option<LiveStore> {
        let meta = fs::metadata(folder).ok()?;
        Some(LiveStore {
            device: meta.dev(),
            inode: meta.ino(),
        })
    }

    /// Whether a write to `path` lands in this store: the nearest of its folders that exists, with each link followed,
    /// is the store's folder or one inside it. A path that climbs by `..` past a folder yet to be made, or that names
    /// no folder from here, lands there for all this can tell.
    pub fn holds(&self, path: &Path) -> bool {
        if path.components().any(|part| part == Component::ParentDir) {
            return true;
        }
        let Ok(absolute) = path::absolute(path) else {
            return true;
        };
        let Some(real) = absolute
            .ancestors()
            .find_map(|folder| fs::canonicalize(folder).ok())
        else {
            return true;
        };
        real.ancestors()
            .any(|folder| LiveStore::at(folder) == Some(*self))
    }
}
