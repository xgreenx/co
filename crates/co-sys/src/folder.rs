//! A folder that only its owner reads, and one held open, whose files are reached through no link.

use std::{
    collections::hash_map::RandomState,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        DirBuilder,
        File,
        Permissions,
    },
    hash::{
        BuildHasher as _,
        Hasher as _,
    },
    io::{
        self,
        ErrorKind,
        Write as _,
    },
    os::{
        fd::OwnedFd,
        unix::{
            ffi::OsStringExt as _,
            fs::{
                DirBuilderExt as _,
                MetadataExt as _,
                PermissionsExt as _,
            },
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

use rustix::{
    fs::{
        AtFlags,
        Dir,
        FileType,
        Mode,
        OFlags,
        fchmod,
        mkdirat,
        open,
        openat,
        renameat,
        statat,
        unlinkat,
    },
    io::Errno,
};

/// A folder of this user's own.
pub trait OwnFolder {
    /// Makes the folder, and each missing one above it, for this user alone. One that stands keeps its permissions.
    fn make_own(&self) -> io::Result<()>;

    /// Removes the folder with all in it, also where a program that wrote there closed a folder of it. None there is no error.
    fn remove_own(&self) -> io::Result<()>;

    /// Removes all in the folder but what `stays` names, as [`OwnFolder::remove_own`] does. One that is not there holds nothing;
    /// a link or a file in its place goes.
    fn keep_only(&self, stays: &[&str]) -> io::Result<()>;

    /// Lets this user into the folder itself, as far as the system does, and leaves those in it as they are. It follows no link.
    fn open_own(&self);
}

/// A folder that a program may have closed.
trait Closed {
    /// Lets this user into each folder of it, as far as the system does. It follows no link.
    fn open_up(&self);
}

impl OwnFolder for Path {
    fn make_own(&self) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(self)
    }

    fn remove_own(&self) -> io::Result<()> {
        let removed = fs::remove_dir_all(self).or_else(|error| match error.kind() {
            ErrorKind::PermissionDenied => {
                self.open_up();
                fs::remove_dir_all(self)
            }
            _ => Err(error),
        });
        match removed {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    fn keep_only(&self, stays: &[&str]) -> io::Result<()> {
        let is = match fs::symlink_metadata(self) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            is => is?,
        };
        if !is.is_dir() {
            return fs::remove_file(self);
        }
        self.open_own();
        for one in fs::read_dir(self)? {
            let one = one?;
            if stays.iter().any(|name| one.file_name() == *name) {
                continue;
            }
            match one.file_type()?.is_dir() {
                true => one.path().remove_own()?,
                false => fs::remove_file(one.path())?,
            }
        }
        Ok(())
    }

    fn open_own(&self) {
        if self.symlink_metadata().is_ok_and(|found| found.is_dir()) {
            // Whatever stays closed is told by what is done with it next.
            fs::set_permissions(self, Permissions::from_mode(0o700)).ok();
        }
    }
}

impl Closed for Path {
    fn open_up(&self) {
        if !self.symlink_metadata().is_ok_and(|found| found.is_dir()) {
            return;
        }
        self.open_own();
        for entry in fs::read_dir(self).into_iter().flatten().flatten() {
            entry.path().open_up();
        }
    }
}

/// A folder as it was opened: what its path leads to later changes nothing for it.
#[derive(Debug)]
pub struct PlainFolder(OwnedFd);

impl PlainFolder {
    const FOLDER: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::CLOEXEC);
    /// The mode 0o644.
    const SHARED: Mode = Mode::RUSR
        .union(Mode::WUSR)
        .union(Mode::RGRP)
        .union(Mode::ROTH);
    const WRITTEN: OFlags = OFlags::WRONLY
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK)
        .union(OFlags::CLOEXEC);

    /// The folder `below` the folder `base`, each part of `below` no link: one is an error, as a part that is no name.
    pub fn below(base: &Path, below: &Path) -> io::Result<PlainFolder> {
        PlainFolder::walk(base, below, false)
    }

    /// The same, where each missing part is made.
    pub fn made_below(base: &Path, below: &Path) -> io::Result<PlainFolder> {
        PlainFolder::walk(base, below, true)
    }

    fn walk(base: &Path, below: &Path, makes: bool) -> io::Result<PlainFolder> {
        let mut folder = open(base, PlainFolder::FOLDER, Mode::empty())?;
        for part in below.components() {
            let Component::Normal(name) = part else {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "a part of the path is no name",
                ));
            };
            if makes {
                match mkdirat(&folder, name, Mode::RWXU | Mode::RWXG | Mode::RWXO) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            folder = openat(
                &folder,
                name,
                PlainFolder::FOLDER | OFlags::NOFOLLOW,
                Mode::empty(),
            )?;
        }
        Ok(PlainFolder(folder))
    }

    /// What to tell of an `error` of this type: that a link stood on the way, where it was one.
    pub fn explained(error: io::Error) -> io::Error {
        match Errno::from_io_error(&error) {
            // As macOS and Linux name it. A file in the place of a folder has the second name too.
            Some(Errno::LOOP | Errno::NOTDIR) => io::Error::new(
                error.kind(),
                "a link stands there or in the place of a folder above it, or a file in that of such a folder, so \
                 nothing was written",
            ),
            _ => error,
        }
    }

    /// Lets this user alone into it.
    pub fn close_to_others(&self) -> io::Result<()> {
        Ok(fchmod(&self.0, Mode::RWXU)?)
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
        let since = Duration::new(
            u64::try_from(found.st_mtime).unwrap_or_default(),
            u32::try_from(found.st_mtime_nsec).unwrap_or_default(),
        );
        Ok(
            (FileType::from_raw_mode(found.st_mode) != FileType::Directory)
                .then_some(SystemTime::UNIX_EPOCH + since),
        )
    }

    /// Adds `data` to the end of its file `name`, by one system call where the system takes it whole; a missing one is made
    /// for everybody to read. A link is an error, a second name of a file as well, and no pipe is waited on.
    pub fn append(&self, name: &OsStr, data: &[u8]) -> io::Result<()> {
        let end = PlainFolder::WRITTEN
            .union(OFlags::APPEND)
            .union(OFlags::CREATE);
        let file = openat(&self.0, name, end, PlainFolder::SHARED)?;
        PlainFolder::alone(file)?.write_all(data)
    }

    /// Puts `data` in the place of its file `name`, whole and for everybody to read whatever the umask, by a file beside it
    /// whose name begins with `spare`. A link of that name is replaced, never written through.
    pub fn replace(&self, name: &OsStr, spare: &str, data: &[u8]) -> io::Result<()> {
        self.replace_as(name, spare, data, 0o644)
    }

    /// Writes `data` as its file `name`, whole and with `mode`. A link in the file's place is refused, and nothing is written
    /// through one. The file beside it that takes its place is named from `name`, so a rule that closes the one closes both.
    pub fn write_plain(&self, name: &OsStr, data: &[u8], mode: u32) -> io::Result<()> {
        match self.open_plain(name) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            Ok(_) | Err(_) => {}
        }
        self.replace_as(name, &format!("{}-", name.to_string_lossy()), data, mode)
    }

    /// [`PlainFolder::replace`], the file of `mode` whatever the umask.
    pub fn replace_as(
        &self,
        name: &OsStr,
        spare: &str,
        data: &[u8],
        mode: u32,
    ) -> io::Result<()> {
        let new = PlainFolder::WRITTEN
            .union(OFlags::CREATE)
            .union(OFlags::EXCL);
        let (beside, file) = loop {
            let beside = OsString::from(format!("{spare}{:016x}", PlainFolder::any()));
            match openat(&self.0, &beside, new, PlainFolder::SHARED) {
                Err(Errno::EXIST) => {}
                made => break (beside, File::from(made?)),
            }
        };
        let written = (|| {
            (&file).write_all(data)?;
            file.set_permissions(Permissions::from_mode(mode))?;
            Ok(renameat(&self.0, &beside, &self.0, name)?)
        })();
        if written.is_err() {
            // The first error is the one to tell.
            unlinkat(&self.0, &beside, AtFlags::empty()).ok();
        }
        written
    }

    /// Gives its file `name` the name `new` in it, in the place of a file that has it. A link itself is renamed, not what it
    /// leads to.
    pub fn rename(&self, name: &OsStr, new: &OsStr) -> io::Result<()> {
        Ok(renameat(&self.0, name, &self.0, new)?)
    }

    /// Cuts its file `name` to `length` bytes. A link is an error, and a second name of a file as well.
    pub fn cut(&self, name: &OsStr, length: u64) -> io::Result<()> {
        let file = openat(&self.0, name, PlainFolder::WRITTEN, Mode::empty())?;
        PlainFolder::alone(file)?.set_len(length)
    }

    /// The file `opened`, refused where it has another name too: a write would change what stands there.
    fn alone(opened: OwnedFd) -> io::Result<File> {
        let file = File::from(opened);
        match file.metadata()?.nlink() {
            0 | 1 => Ok(file),
            _ => Err(io::Error::new(
                ErrorKind::InvalidInput,
                "the file has another name too",
            )),
        }
    }

    /// Deletes the folder `name` in it, where that is empty; whether it was.
    pub fn remove_empty(&self, name: &OsStr) -> io::Result<bool> {
        match unlinkat(&self.0, name, AtFlags::REMOVEDIR) {
            Ok(()) => Ok(true),
            Err(Errno::NOTEMPTY | Errno::EXIST) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// A number that no other call is likely to give: the standard library seeds its hashers by chance.
    fn any() -> u64 {
        RandomState::new().build_hasher().finish()
    }

    /// Deletes `name` in it, which is no folder.
    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        Ok(unlinkat(&self.0, name, AtFlags::empty())?)
    }
}
