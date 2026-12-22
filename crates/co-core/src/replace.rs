//! A file replaced whole.

use std::fs::Permissions;
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

/// A file replaced whole: a reader sees the old file or the new one, never part of one.
pub trait Replace {
    /// Replaces the file with `bytes` through a new file beside it, which goes when the write fails. The file is
    /// readable by its owner alone; a link at the path is replaced, never written through. Its folder must stand.
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()>;
}

impl Replace for Path {
    fn replace_with(&self, bytes: &[u8]) -> io::Result<()> {
        let folder = self
            .parent()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "a file needs a folder"))?;
        let mut spare = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o600))
            .tempfile_in(folder)?;
        spare.write_all(bytes)?;
        spare.persist(self).map_err(|error| error.error)?;
        Ok(())
    }
}
