//! The copies of runs of a commit whose run was cut off, and the room that the copies leave on the disk.

use std::{
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
};
use co_run::{
    KeptBuild,
    Lanes,
    Runs,
    RunsError,
};
use jiff::Timestamp;

use crate::duty::{
    Duty,
    Tell,
};

/// Why a pass removed less than it was to.
#[derive(Debug, thiserror::Error)]
pub enum Uncleared {
    /// The queue or a copy.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// The settings of the lanes.
    #[error(transparent)]
    Lanes(#[from] ConfigError),
}

/// The duty that removes the copies whose run is gone, and output that no run uses while the disk is short.
pub struct LeftCopies {
    /// The settings, whose lanes say how much room the copies leave.
    pub build: Build,
    /// The queue.
    pub runs: Runs,
    /// What else is compiled on this machine and goes last.
    pub beside: Vec<KeptBuild>,
}

impl Duty for LeftCopies {
    const REST: Duration = Duration::from_secs(10);
    const NAME: &'static str = "left-copies";
    /// A process that dies changes no file of the queue.
    const EVERY: Duration = Duration::from_secs(300);

    type Told = ();
    type Error = Uncleared;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.runs.folder().to_owned()]
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Uncleared> {
        for folder in self.runs.clear_left_copies()? {
            tracing::info!(folder = %folder.display(), "the copy of a run that was cut off is gone");
        }
        for folder in self
            .runs
            .keep_room(&Lanes::of(&self.build)?, &self.beside)?
        {
            tracing::info!(folder = %folder.display(), "what was compiled there is gone, for its room on the disk");
        }
        Ok(Vec::new())
    }
}
