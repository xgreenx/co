//! A file or a folder cloned by its path alone.

use std::{
    ffi::CString,
    io,
    os::unix::ffi::OsStrExt as _,
    path::Path,
};

/// A path whose file or folder macOS clones without anybody opening it: what may not be read is refused at the clone itself.
pub trait ClonedByPath {
    /// Clones it to `to`, where nothing stands yet.
    fn cloned_to(&self, to: &Path) -> io::Result<()>;
}

impl ClonedByPath for Path {
    fn cloned_to(&self, to: &Path) -> io::Result<()> {
        let from = CString::new(self.as_os_str().as_bytes())?;
        let to = CString::new(to.as_os_str().as_bytes())?;
        // SAFETY: both texts end in a NUL and outlive the call, which reads them alone; no flag is set.
        match unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}
