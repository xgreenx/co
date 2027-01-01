//! What of this machine a build in the fence starts and reads, beside the toolchain: whoever runs it names the folders.

use std::{
    fmt,
    path::{
        Component,
        Path,
        PathBuf,
    },
    str::FromStr,
};

/// All of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Opened<'o> {
    /// The folders of programs.
    pub starts: &'o [Started],
    /// The folders of files.
    pub reads: &'o [Lent],
}

/// A folder whose programs a build starts and finds by their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// It, by its path without links.
    pub folder: PathBuf,
    /// Where it lies in the home folder, if it does. It is found there in the build's own home too.
    in_home: Option<PathBuf>,
}

/// A folder that a build reads and starts nothing of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lent {
    /// The variable that tells the build where it is.
    pub variable: String,
    /// It, by its path without links.
    pub folder: PathBuf,
}

/// A text that names no such folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "no folder for a build: `<path>` and its place in the home folder, a line each, or `<VARIABLE>=<path>`"
)]
pub struct NoFolder;

impl Started {
    /// The one at `folder`, which lies in the home folder at `in_home`.
    pub fn at(folder: PathBuf, in_home: Option<PathBuf>) -> Result<Started, NoFolder> {
        let is_below = |path: &PathBuf| {
            let mut parts = path.components().peekable();
            parts.peek().is_some()
                && parts.all(|part| matches!(part, Component::Normal(_)))
        };
        match folder.is_absolute() && in_home.as_ref().is_none_or(is_below) {
            true => Ok(Started { folder, in_home }),
            false => Err(NoFolder),
        }
    }

    pub(crate) fn in_home(&self) -> Option<&Path> {
        self.in_home.as_deref()
    }
}

impl fmt::Display for Started {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.folder.display())?;
        match &self.in_home {
            Some(place) => write!(f, "\n{}", place.display()),
            None => Ok(()),
        }
    }
}

impl FromStr for Started {
    type Err = NoFolder;

    fn from_str(text: &str) -> Result<Started, NoFolder> {
        let (folder, in_home) = match text.split_once('\n') {
            Some((folder, place)) => (folder, Some(place.into())),
            None => (text, None),
        };
        Started::at(folder.into(), in_home)
    }
}

impl fmt::Display for Lent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}={}", self.variable, self.folder.display())
    }
}

impl FromStr for Lent {
    type Err = NoFolder;

    fn from_str(text: &str) -> Result<Lent, NoFolder> {
        let (variable, folder) = text.split_once('=').ok_or(NoFolder)?;
        let folder = PathBuf::from(folder);
        match !variable.is_empty() && folder.is_absolute() {
            true => Ok(Lent {
                variable: variable.to_owned(),
                folder,
            }),
            false => Err(NoFolder),
        }
    }
}
