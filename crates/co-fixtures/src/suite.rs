//! `Suite`: one test's temporary world, removed when the test ends.

use std::{
    io,
    path::Path,
};
use tempfile::TempDir;

/// One test's world: a temporary folder holding its task store and clones, removed when the suite drops.
#[derive(Debug)]
pub struct Suite {
    root: TempDir,
}

impl Suite {
    /// A suite in a new, empty temporary folder.
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            root: TempDir::new()?,
        })
    }

    /// The folder the suite's store and clones live in.
    pub fn root(&self) -> &Path {
        self.root.path()
    }
}
