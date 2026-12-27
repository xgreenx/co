//! The files of a folder copied into another one.

use std::{
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

/// A folder whose files can be copied.
pub trait CopyFiles {
    /// Copies the regular files under it into the folder `to`, folders included; what is named as one of `left_out` stays
    /// behind at every depth, and so does a link, which may lead out of the folder.
    fn copy_files(&self, to: &Path, left_out: &[&str]) -> Result<(), Uncopied>;
}

/// A folder or a file that was not copied.
#[derive(Debug, thiserror::Error)]
#[error("{}: {source}", .path.display())]
pub struct Uncopied {
    /// Where it failed.
    pub path: PathBuf,
    /// Why.
    pub source: io::Error,
}

impl Uncopied {
    fn at(path: &Path) -> impl FnOnce(io::Error) -> Uncopied {
        let path = path.to_owned();
        |source| Uncopied { path, source }
    }
}

impl CopyFiles for Path {
    fn copy_files(&self, to: &Path, left_out: &[&str]) -> Result<(), Uncopied> {
        fs::create_dir_all(to).map_err(Uncopied::at(to))?;
        for entry in fs::read_dir(self).map_err(Uncopied::at(self))? {
            let entry = entry.map_err(Uncopied::at(self))?;
            let name = entry.file_name();
            if left_out.iter().any(|left| name == *left) {
                continue;
            }
            let (from, to) = (entry.path(), to.join(name));
            let kind = entry.file_type().map_err(Uncopied::at(&from))?;
            if kind.is_dir() {
                from.copy_files(&to, left_out)?;
            } else if kind.is_file() {
                fs::copy(&from, &to).map_err(Uncopied::at(&from))?;
            }
        }
        Ok(())
    }
}
