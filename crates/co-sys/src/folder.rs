//! A folder that only its owner reads.

use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::Path;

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
