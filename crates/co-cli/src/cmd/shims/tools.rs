//! The folder of links that stands on a session's PATH in place of the folders that hold cargo or forge: each program of
//! those folders is reached by its name, but those that co starts itself or that install a toolchain.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process,
    sync::atomic::{
        AtomicU64,
        Ordering,
    },
};

use co_core::{
    Home,
    IfThere as _,
};
use co_run::ProgramFolders;
use co_sys::PlainFolder;
use rustix::io::Errno;

/// The programs that get no link, and by which a folder is hidden: co starts cargo and forge, and rustup and foundryup install a
/// toolchain.
const UNLINKED: [&str; 4] = ["cargo", "forge", "rustup", "foundryup"];

/// The number of the next fresh link of this process: the daemon lays for sessions that start at once, on threads of
/// one process, so the pid alone names no link of its own.
static FRESH: AtomicU64 = AtomicU64::new(0);

/// The daemon's folder of links, and the folders whose programs it links.
#[derive(Clone, Debug)]
pub struct Tools {
    home: PathBuf,
    /// The folder of links, which the daemon alone writes.
    pub folder: PathBuf,
    /// The folders which leave a session's PATH: those of the settings that hold a program of [`UNLINKED`], or are not there
    /// yet.
    pub hidden: Vec<PathBuf>,
}

impl Tools {
    /// The links in the daemon's folder `state`, of the programs that lie in `folders` under `home`.
    pub fn of(home: &Home, state: &Path, folders: &ProgramFolders) -> Tools {
        let hides = |folder: &PathBuf| {
            !folder.exists() || UNLINKED.iter().any(|name| folder.join(name).exists())
        };
        Tools {
            folder: state.join("tools"),
            home: home.path().to_owned(),
            hidden: folders.within(home.path()).filter(hides).collect(),
        }
    }

    /// Lays a link for each program of the hidden folders but [`UNLINKED`], the first folder's where both hold one, each
    /// put in place in one move, and removes the links whose program is gone. A hidden folder that is reached by a link
    /// gives none: the daemon names nothing of what the link leads to.
    pub fn lay(&self) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let mut linked = BTreeSet::new();
        for hidden in &self.hidden {
            let below = hidden.strip_prefix(&self.home).map_err(io::Error::other)?;
            let folder = match PlainFolder::below(&self.home, below) {
                Ok(folder) => folder,
                Err(error) => match Errno::from_io_error(&error) {
                    Some(Errno::NOENT) => continue,
                    // A link, as Linux and macOS name it.
                    Some(Errno::LOOP | Errno::NOTDIR) => {
                        tracing::warn!(folder = %hidden.display(), "a link leads there: none of its programs is linked");
                        continue;
                    }
                    _ => return Err(error),
                },
            };
            for name in folder.names()? {
                if UNLINKED.iter().any(|unlinked| name == *unlinked)
                    || linked.contains(&name)
                {
                    continue;
                }
                self.link(&name, &hidden.join(&name))?;
                linked.insert(name);
            }
        }
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            // A name with a leading dot is a link that another lay is putting in place.
            if !linked.contains(&name) && !name.as_encoded_bytes().starts_with(b".") {
                fs::remove_file(entry.path()).if_there()?;
            }
        }
        Ok(())
    }

    /// The link `name` to `program`, left as it is where it points there already.
    fn link(&self, name: &OsString, program: &Path) -> io::Result<()> {
        let at = self.folder.join(name);
        // What is no link of ours is replaced; macOS may also refuse the look while another lay moves its link there.
        if fs::read_link(&at).is_ok_and(|to| to == program) {
            return Ok(());
        }
        let fresh = self.folder.join(format!(
            ".{}.{}.{}",
            name.to_string_lossy(),
            process::id(),
            FRESH.fetch_add(1, Ordering::Relaxed)
        ));
        symlink(program, &fresh)?;
        fs::rename(&fresh, &at)
    }
}
