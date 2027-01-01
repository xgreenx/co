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
    /// The regular files under it, each by its path below it. What is named as one of `left_out` is passed over at every
    /// depth, and so is a link, which may lead out of the folder.
    fn plain_files(&self, left_out: &[&str]) -> Result<Vec<PathBuf>, Uncopied>;

    /// Copies its [`CopyFiles::plain_files`] into the folder `to`, each with the folders above it.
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
    fn plain_files(&self, left_out: &[&str]) -> Result<Vec<PathBuf>, Uncopied> {
        let mut files = Vec::new();
        for entry in fs::read_dir(self).map_err(Uncopied::at(self))? {
            let entry = entry.map_err(Uncopied::at(self))?;
            let name = entry.file_name();
            if left_out.iter().any(|left| name == *left) {
                continue;
            }
            let path = entry.path();
            let kind = entry.file_type().map_err(Uncopied::at(&path))?;
            if kind.is_dir() {
                let below = path.plain_files(left_out)?;
                files.extend(below.iter().map(|file| Path::new(&name).join(file)));
            } else if kind.is_file() {
                files.push(PathBuf::from(name));
            }
        }
        Ok(files)
    }

    fn copy_files(&self, to: &Path, left_out: &[&str]) -> Result<(), Uncopied> {
        fs::create_dir_all(to).map_err(Uncopied::at(to))?;
        for file in self.plain_files(left_out)? {
            let (from, to) = (self.join(&file), to.join(&file));
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder).map_err(Uncopied::at(folder))?;
            }
            fs::copy(&from, &to).map_err(Uncopied::at(&from))?;
        }
        Ok(())
    }
}
