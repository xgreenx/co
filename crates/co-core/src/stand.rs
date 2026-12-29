//! The one path where kept build folders are built in, and the folder that begins as a copy of another.

use std::{
    ffi::OsString,
    fs,
    io,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use crate::{
    Command,
    CommandRunner,
    IfThere as _,
    Refuses,
    RunError,
    System,
};

/// What copies a folder with the times of its files, each file's blocks shared with the first until one of them is
/// written.
const COPY: &[&str] = if cfg!(target_os = "macos") {
    &["/bin/cp", "-Rcp"]
} else {
    &["cp", "-Rp", "--reflink=auto"]
};
/// How long that may take.
const COPYING: Duration = Duration::from_secs(5 * 60);

/// Where folders are built in, one at a time: each stands there under one name while it is, since cargo compiles a package
/// again whose source lies at another path. A link tells whose the folder there is, also where the process that put it there
/// ended meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stand {
    /// What a link that names no whole path starts from.
    pub of: PathBuf,
    /// Where they stand.
    pub at: PathBuf,
    /// The link, whose end is the folder's own name with an ending.
    pub link: PathBuf,
}

impl Stand {
    /// The folder, by its own name, that stands there.
    pub fn whose(&self) -> io::Result<Option<PathBuf>> {
        let named = fs::read_link(&self.link).if_there()?;
        Ok(named.map(|named| self.of.join(named).with_extension("")))
    }

    /// Has `folder` stand there, where none does; `named` is what the link leads to.
    pub fn take(&self, folder: &Path, named: &Path) -> io::Result<()> {
        symlink(named, &self.link)?;
        fs::rename(folder, &self.at)
    }

    /// Gives the folder that stands there its own name again; one that is nobody's goes. Nothing may run in it any more.
    pub fn leave(&self) -> io::Result<()> {
        if self.at.exists() {
            match self.whose()? {
                Some(own) if !own.exists() => fs::rename(&self.at, own),
                _ => fs::remove_dir_all(&self.at),
            }?;
        }
        fs::remove_file(&self.link).if_there().map(drop)
    }
}

/// Why a folder did not begin as a copy of another.
#[derive(Debug, thiserror::Error)]
pub enum NotBegun {
    /// Its copy failed.
    #[error(transparent)]
    Copy(#[from] RunError),
    /// A folder on the way.
    #[error("{path}: {source}", path = .path.display())]
    Io {
        /// Where.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Refuses for NotBegun {}

/// A folder that another one begins as.
pub trait BeginsAnother {
    /// How the name of a folder ends until it is copied whole.
    const HALF: &'static str = ".half";

    /// Makes `folder`, which is not there, a copy of this one; it has its name once it is whole.
    fn begin(&self, folder: &Path) -> Result<(), NotBegun>;
}

impl BeginsAnother for Path {
    fn begin(&self, folder: &Path) -> Result<(), NotBegun> {
        let mut half = OsString::from(folder);
        half.push(<Path as BeginsAnother>::HALF);
        let half = PathBuf::from(half);
        let refused = |source| NotBegun::Io {
            path: half.clone(),
            source,
        };
        fs::remove_dir_all(&half).if_there().map_err(refused)?;
        let words = COPY.iter().map(|word| (*word).to_owned());
        let paths = [self, half.as_path()].map(|path| path.display().to_string());
        let copy = Command::new(words.chain(paths), COPYING);
        System::default().run(&copy)?.checked()?;
        fs::rename(&half, folder).map_err(refused)
    }
}
