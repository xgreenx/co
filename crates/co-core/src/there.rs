//! The answers of calls on files: what is not there told from what cannot be read, and the path that an error is about.

use std::{
    io::{
        self,
        ErrorKind,
    },
    path::Path,
};

/// The answer of a call on a file or a folder that may not be there.
pub trait IfThere<T> {
    /// The answer; none where there is no such file or folder. Any other error stays one.
    fn if_there(self) -> io::Result<Option<T>>;
}

impl<T> IfThere<T> for io::Result<T> {
    fn if_there(self) -> io::Result<Option<T>> {
        match self {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            answer => answer.map(Some),
        }
    }
}

/// An error that names the path it is about.
pub trait OfPath<T> {
    /// It, with `path` before its reason.
    fn of(self, path: &Path) -> io::Result<T>;
}

impl<T> OfPath<T> for io::Result<T> {
    fn of(self, path: &Path) -> io::Result<T> {
        self.map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
    }
}
