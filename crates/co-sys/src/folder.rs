//! A folder that only its owner reads, and one held open, whose files are reached through no link.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        DirBuilder,
        File,
    },
    io,
    os::{
        fd::OwnedFd,
        unix::{
            ffi::OsStringExt as _,
            fs::DirBuilderExt as _,
        },
    },
    path::{
        Component,
        Path,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use rustix::fs::{
    AtFlags,
    Dir,
    FileType,
    Mode,
    OFlags,
    open,
    openat,
    statat,
    unlinkat,
};

/// A folder of this user's own.
pub trait OwnFolder {
    /// Makes the folder, and each missing one above it, for this user alone. One that stands keeps its permissions.
    fn make_own(&self) -> io::Result<()>;
}

impl OwnFolder for Path {
    fn make_own(&self) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(self)
    }
}

/// A folder as it was opened: what its path leads to later changes nothing for it.
#[derive(Debug)]
pub struct PlainFolder(OwnedFd);

impl PlainFolder {
    const FOLDER: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::CLOEXEC);

    /// The folder `below` the folder `base`, each part of `below` no link: one is an error, as a part that is no name.
    pub fn below(base: &Path, below: &Path) -> io::Result<PlainFolder> {
        let mut folder = open(base, PlainFolder::FOLDER, Mode::empty())?;
        for part in below.components() {
            let Component::Normal(name) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a part of the path is no name",
                ));
            };
            folder = openat(
                &folder,
                name,
                PlainFolder::FOLDER | OFlags::NOFOLLOW,
                Mode::empty(),
            )?;
        }
        Ok(PlainFolder(folder))
    }

    /// The names in it.
    pub fn names(&self) -> io::Result<Vec<OsString>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            let name = OsString::from_vec(entry?.file_name().to_bytes().to_vec());
            if name != "." && name != ".." {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Its file `name` opened to read; none where that is no regular file. A link is an error, `ELOOP`, and no pipe is
    /// waited on.
    pub fn open_plain(&self, name: &OsStr) -> io::Result<Option<File>> {
        let plain =
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = File::from(openat(&self.0, name, plain, Mode::empty())?);
        Ok(file.metadata()?.is_file().then_some(file))
    }

    /// When `name` in it was last written, a link itself and not what it leads to; none for a folder.
    pub fn written(&self, name: &OsStr) -> io::Result<Option<SystemTime>> {
        let found = statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
        // A time before 1970 counts as the start of it.
        let since =
            Duration::from_secs(u64::try_from(found.st_mtime).unwrap_or_default());
        Ok(
            (FileType::from_raw_mode(found.st_mode) != FileType::Directory)
                .then_some(SystemTime::UNIX_EPOCH + since),
        )
    }

    /// Deletes `name` in it, which is no folder.
    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        Ok(unlinkat(&self.0, name, AtFlags::empty())?)
    }
}
