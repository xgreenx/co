//! A file replaced whole.

use std::fs::{File, Permissions};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use tempfile::NamedTempFile;

/// A file replaced whole: a reader sees the old file or the new one, never part of one.
pub trait Replace {
    /// Replaces the file with `bytes` through a new file beside it, which goes when the write fails. The file is
    /// readable by its owner alone; a link at the path is replaced, never written through. Its folder must stand.
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()>;

    /// [`Replace::replace_with`], on the disk once it returns: a power cut brings back no older file.
    fn replace_synced(&self, bytes: &[u8]) -> io::Result<()>;

    /// [`Replace::replace_with`], with the file's `mode` set before a byte is written. A mode that lets others write is
    /// refused.
    fn replace_as(&self, bytes: &[u8], mode: u32) -> io::Result<()>;
}

/// A new file of `mode` with `bytes` in the folder of `path`, and that folder.
fn beside<'p>(path: &'p Path, bytes: &[u8], mode: u32) -> io::Result<(NamedTempFile, &'p Path)> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "a file needs a folder"))?;
    let mut spare = tempfile::Builder::new()
        .permissions(Permissions::from_mode(mode))
        .tempfile_in(folder)?;
    spare.write_all(bytes)?;
    Ok((spare, folder))
}

impl Replace for Path {
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()> {
        self.replace_as(bytes, 0o600)
    }

    fn replace_synced(&self, bytes: &[u8]) -> io::Result<()> {
        let (spare, folder) = beside(self, bytes, 0o600)?;
        spare.as_file().sync_all()?;
        spare.persist(self).map_err(|error| error.error)?;
        File::open(folder)?.sync_all()
    }

    fn replace_as(&self, bytes: &[u8], mode: u32) -> io::Result<()> {
        if mode & 0o022 != 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                format!("mode {mode:o} lets others write"),
            ));
        }
        let (spare, _) = beside(self, bytes, mode)?;
        spare.persist(self).map_err(|error| error.error)?;
        Ok(())
    }
}
