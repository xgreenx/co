//! `Prepared`: a folder one test makes and every test of the program copies, such as a git repository with a commit.

use std::{
    env,
    error::Error,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::UNIX_EPOCH,
};

/// A folder kept beside the test program that made it, until the program is built again.
///
/// A copy lies at another path than the folder [`Prepared::new`]'s function filled, so nothing in it may name its own
/// absolute path: no linked work tree, and no remote named by an absolute path. The function reads nothing that can
/// change without a new build, such as this repository's own files at run time.
#[derive(Debug)]
pub struct Prepared {
    name: &'static str,
    fill: fn(&Path) -> Result<(), Box<dyn Error>>,
}

impl Prepared {
    /// The folder `fill` fills, given it empty; `name` is its own among the program's.
    pub const fn new(
        name: &'static str,
        fill: fn(&Path) -> Result<(), Box<dyn Error>>,
    ) -> Prepared {
        Prepared { name, fill }
    }

    /// Makes `to`, which must not exist, a copy of the folder.
    pub fn copy(&self, to: &Path) -> Result<(), Box<dyn Error>> {
        self.copy_part("", to)
    }

    /// Makes `to`, which must not exist, a copy of the folder `part` in the folder.
    pub fn copy_part(&self, part: &str, to: &Path) -> Result<(), Box<dyn Error>> {
        Ok(Folder(&self.keep()?.join(part)).copy(to)?)
    }

    /// The kept folder, filled when no run of this build has. It is filled under another name and renamed whole, so a
    /// second run of the program never sees it half made.
    fn keep(&self) -> Result<PathBuf, Box<dyn Error>> {
        let program = env::current_exe()?;
        let built = fs::metadata(&program)?
            .modified()?
            .duration_since(UNIX_EPOCH)?;
        let builds = program.with_extension("prepared");
        let build = builds.join(built.as_nanos().to_string());
        let kept = build.join(self.name);
        if kept.exists() {
            return Ok(kept);
        }
        fs::create_dir_all(&build)?;
        for old in fs::read_dir(&builds)?.flatten().map(|entry| entry.path()) {
            if old != build {
                // Another run of the program may be removing it too.
                let _ = fs::remove_dir_all(old);
            }
        }
        let aside = tempfile::Builder::new().prefix(".").tempdir_in(&build)?;
        let filled = aside.path().join(self.name);
        fs::create_dir(&filled)?;
        (self.fill)(&filled)?;
        match fs::rename(&filled, &kept) {
            Err(why) if !kept.exists() => Err(why.into()),
            _ => Ok(kept),
        }
    }
}

/// A folder to copy.
#[derive(Debug)]
pub struct Folder<'a>(pub &'a Path);

impl Folder<'_> {
    /// Copies the folder to `to`, which must not exist: on APFS as one clone, elsewhere file by file.
    pub fn copy(&self, to: &Path) -> io::Result<()> {
        #[cfg(target_vendor = "apple")]
        {
            use rustix::{
                fs::{
                    CWD,
                    CloneFlags,
                    fclonefileat,
                },
                io::Errno,
            };
            match fclonefileat(fs::File::open(self.0)?, CWD, to, CloneFlags::empty()) {
                Err(Errno::XDEV | Errno::NOTSUP) => {}
                cloned => return Ok(cloned?),
            }
        }
        self.copy_files(to)
    }

    fn copy_files(&self, to: &Path) -> io::Result<()> {
        fs::create_dir(to)?;
        for entry in fs::read_dir(self.0)? {
            let entry = entry?;
            let (from, to, kind) =
                (entry.path(), to.join(entry.file_name()), entry.file_type()?);
            if kind.is_dir() {
                Folder(&from).copy_files(&to)?;
            } else if kind.is_symlink() {
                std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
            } else {
                fs::copy(from, to)?;
            }
        }
        Ok(())
    }
}
