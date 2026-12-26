//! How many bytes of the disk files take.

use std::{
    collections::HashSet,
    fs::{
        self,
        Metadata,
    },
    io::{
        self,
        ErrorKind,
    },
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

/// The bytes of the files counted so far, each file once however many names it has.
#[derive(Debug, Default)]
pub struct Size {
    /// The bytes.
    pub bytes: u64,
    seen: HashSet<(u64, u64)>,
    /// The disk the first of them stands on.
    disk: Option<u64>,
}

impl Size {
    /// The bytes of `paths` together.
    pub fn of(paths: &[PathBuf]) -> io::Result<u64> {
        let mut size = Size::default();
        paths.iter().try_for_each(|path| size.add(path))?;
        Ok(size.bytes)
    }

    /// Counts `path` and all in it. No link is followed, and a file that went meanwhile counts
    /// nothing. Refused where another disk is mounted in it.
    pub fn add(&mut self, path: &Path) -> io::Result<()> {
        let Some(held) = Size::if_there(fs::symlink_metadata(path))? else {
            return Ok(());
        };
        if *self.disk.get_or_insert(held.dev()) != held.dev() {
            return Err(io::Error::other(format!(
                "{} stands on another disk",
                path.display()
            )));
        }
        self.count(&held);
        if !held.is_dir() {
            return Ok(());
        }
        let Some(entries) = Size::if_there(fs::read_dir(path))? else {
            return Ok(());
        };
        for entry in entries {
            self.add(&entry?.path())?;
        }
        Ok(())
    }

    fn if_there<T>(answer: io::Result<T>) -> io::Result<Option<T>> {
        match answer {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            answer => answer.map(Some),
        }
    }

    fn count(&mut self, held: &Metadata) {
        /// The unit of [`MetadataExt::blocks`].
        const BLOCK: u64 = 512;
        if held.nlink() < 2 || held.is_dir() || self.seen.insert((held.dev(), held.ino()))
        {
            self.bytes += held.blocks() * BLOCK;
        }
    }
}
