//! The folder of what a command that merges writes.

use std::{
    fs,
    io::{
        self,
        ErrorKind,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Home,
    IfThere as _,
    daemon::StoreId,
};

/// The folder of what a command that merges writes for one task store: the acts' locks, which it shares with the daemon, and
/// its own copies in which a revert is tried. It holds no record, so a lock may keep the daemon's folder from such a
/// command and leave it this one.
#[derive(Clone, Debug)]
pub struct ActsFolder {
    path: PathBuf,
    /// Where a `co` before this has the locks: in the daemon's folder.
    before: PathBuf,
}

impl ActsFolder {
    /// The one of the store `id` in `home`.
    pub fn of(home: &Home, id: &StoreId) -> ActsFolder {
        ActsFolder {
            path: home.state().join("acts").join(id.as_str()),
            before: home.state_dir(id).join("acts"),
        }
    }

    /// Its path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The folder of the locks in it, which stands then. One that a `co` before this laid in the daemon's folder moves here
    /// with the locks held in it, and a link stands in its place: so both versions take the same locks.
    pub fn locks(&self) -> io::Result<PathBuf> {
        let ActsFolder { path, before } = self;
        let locks = path.join("locks");
        fs::create_dir_all(path)?;
        let older = fs::symlink_metadata(before).if_there()?;
        if older.is_some_and(|older| older.is_dir()) && !locks.try_exists()? {
            match fs::rename(before, &locks).if_there() {
                Ok(_) => {}
                // Another process moved it meanwhile.
                Err(_) if locks.try_exists()? => {}
                Err(why) => return Err(why),
            }
        }
        fs::create_dir_all(&locks)?;
        // Something may stand there, no daemon have run yet, or a lock keep its folder from this command: the daemon lays the
        // link then.
        let left = [
            ErrorKind::AlreadyExists,
            ErrorKind::NotFound,
            ErrorKind::PermissionDenied,
        ];
        if let Err(why) = symlink(&locks, before)
            && !left.contains(&why.kind())
        {
            return Err(why);
        }
        Ok(locks)
    }
}
