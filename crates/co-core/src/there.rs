//! What is not there told from what cannot be read.

use std::io::{self, ErrorKind};

/// The answer of a call on a file or a folder that may not be there.
pub trait IfThere<T> {
    /// Why the call failed.
    type Error;

    /// The answer; none where there is no such file or folder. Any other error stays one.
    fn if_there(self) -> Result<Option<T>, Self::Error>;
}

impl<T> IfThere<T> for io::Result<T> {
    type Error = io::Error;

    fn if_there(self) -> io::Result<Option<T>> {
        match self {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            answer => answer.map(Some),
        }
    }
}
