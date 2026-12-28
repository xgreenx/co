//! The folder of links that stands on a session's PATH in place of the folders of rustup's and Foundry's programs: each
//! program of those folders is reached by its name, but those that co starts itself or that install a toolchain.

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

/// The programs of those folders that get no link: co starts cargo and forge, and rustup and foundryup install a
/// toolchain.
const UNLINKED: [&str; 4] = ["cargo", "forge", "rustup", "foundryup"];

/// The number of the next fresh link of this process: the daemon lays for sessions that start at once, on threads of
/// one process, so the pid alone names no link of its own.
static FRESH: AtomicU64 = AtomicU64::new(0);

/// The daemon's folder of links, and the folders whose programs it links.
#[derive(Clone, Debug)]
pub struct Tools {
    /// The folder of links, which the daemon alone writes.
    pub folder: PathBuf,
    /// The folders of the real programs, which leave a session's PATH: `~/.cargo/bin` and `~/.foundry/bin`.
    pub hidden: [PathBuf; 2],
}

impl Tools {
    /// The links in the daemon's folder `state`, of the programs under `home`.
    pub fn of(home: &Home, state: &Path) -> Tools {
        Tools {
            folder: state.join("tools"),
            hidden: [
                home.path().join(".cargo").join("bin"),
                home.path().join(".foundry").join("bin"),
            ],
        }
    }

    /// Lays a link for each program of the hidden folders but [`UNLINKED`], the first folder's where both hold one, each
    /// put in place in one move, and removes the links whose program is gone.
    pub fn lay(&self) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        let mut linked = BTreeSet::new();
        for hidden in &self.hidden {
            let Some(entries) = fs::read_dir(hidden).if_there()? else {
                continue;
            };
            for entry in entries {
                let name = entry?.file_name();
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
        if fs::read_link(&at).if_there()?.as_deref() == Some(program) {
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
