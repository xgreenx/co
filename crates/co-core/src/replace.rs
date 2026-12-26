//! A file replaced whole.

use std::{
    fs::{
        File,
        Permissions,
    },
    io::{
        self,
        ErrorKind,
        Write as _,
    },
    os::unix::fs::PermissionsExt as _,
    path::Path,
};

use tempfile::NamedTempFile;

/// A file replaced whole: a reader sees the old file or the new one, never part of one.
pub trait Replace {
    /// Replaces the file with `bytes` through a new file beside it, which goes when the write fails. The file is
    /// readable by its owner alone; a link at the path is replaced, never written through. Its folder must stand.
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()>;

    /// [`Replace::replace_with`], on the disk once it returns: a power cut brings back no older file.
    fn replace_synced(&self, bytes: &[u8]) -> io::Result<()>;
}

/// How the name of a new file begins that is to take another's place.
pub const SPARE: &str = ".tmp";

/// A new file with `bytes` in the folder of `path`, and that folder. It has `mode` whatever the umask, and its name
/// begins with `name`, by which one that a kill leaves behind is known.
pub fn beside<'p>(
    path: &'p Path,
    name: &str,
    bytes: &[u8],
    mode: u32,
) -> io::Result<(NamedTempFile, &'p Path)> {
    let folder = path.parent().ok_or_else(|| {
        io::Error::new(ErrorKind::InvalidInput, "a file needs a folder")
    })?;
    let mut spare = tempfile::Builder::new().prefix(name).tempfile_in(folder)?;
    spare.write_all(bytes)?;
    spare
        .as_file()
        .set_permissions(Permissions::from_mode(mode))?;
    Ok((spare, folder))
}

impl Replace for Path {
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()> {
        let (spare, _) = beside(self, SPARE, bytes, 0o600)?;
        spare.persist(self).map(drop).map_err(|error| error.error)
    }

    fn replace_synced(&self, bytes: &[u8]) -> io::Result<()> {
        let (spare, folder) = beside(self, SPARE, bytes, 0o600)?;
        spare.as_file().sync_all()?;
        spare.persist(self).map_err(|error| error.error)?;
        File::open(folder)?.sync_all()
    }
}
