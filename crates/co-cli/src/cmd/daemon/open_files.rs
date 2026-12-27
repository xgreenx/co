//! How many files the daemon may hold open at once.

use std::io;

use rustix::process::{
    Resource,
    Rlimit,
    getrlimit,
    setrlimit,
};

/// The files the daemon may hold open: launchd gives a program 256, which its first reads after a start use up.
const ENOUGH: u64 = 4_096;

/// The limit of this process.
pub(crate) struct OpenFiles;

impl OpenFiles {
    /// Raises the limit to [`ENOUGH`], or as near as the system lets this process go. A higher one stays.
    pub(crate) fn raise() -> io::Result<()> {
        let limit = getrlimit(Resource::Nofile);
        let enough = limit.maximum.map_or(ENOUGH, |most| most.min(ENOUGH));
        if limit.current.is_none_or(|now| now >= enough) {
            return Ok(());
        }
        let raised = Rlimit {
            current: Some(enough),
            ..limit
        };
        Ok(setrlimit(Resource::Nofile, raised)?)
    }
}
