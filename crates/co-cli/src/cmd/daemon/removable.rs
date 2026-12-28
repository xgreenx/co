//! What no command of a member may remove, by the lock of its commands.

use std::path::PathBuf;

use co_core::{
    Build,
    Refusal,
};
use co_disk::{
    Closes,
    IsClosed,
};

use crate::cmd::hook::shelltoml::ShellToml;

/// The paths that the lock in the settings of `build` closes or keeps in `home`.
pub(crate) struct LockedPaths {
    /// The company's settings.
    pub(crate) build: Build,
    /// The account's home.
    pub(crate) home: PathBuf,
}

impl Closes for LockedPaths {
    /// A link in the way to a closed place closes what it leads to as well.
    fn closed(&self) -> Result<IsClosed, Refusal> {
        let shell = ShellToml::of(&self.build).map_err(Refusal::of)?;
        let Some(lock) = shell.lock else {
            return Ok(Box::new(|_| false));
        };
        let (lock, _) = lock.standing(&self.home).map_err(Refusal::of)?;
        let closed = lock.unremovable(&self.home).map_err(Refusal::of)?;
        Ok(Box::new(move |path| closed.holds(path)))
    }
}
