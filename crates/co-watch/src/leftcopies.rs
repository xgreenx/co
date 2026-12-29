//! The copies of runs of a commit whose run was cut off: a run empties its own, unless it was ended from outside or died.

use std::{
    path::PathBuf,
    time::Duration,
};

use co_run::{
    Runs,
    RunsError,
};
use jiff::Timestamp;

use crate::duty::{
    Duty,
    Tell,
};

/// The duty that removes the copies whose run is gone.
pub struct LeftCopies {
    /// The queue.
    pub runs: Runs,
}

impl Duty for LeftCopies {
    const REST: Duration = Duration::from_secs(10);
    const NAME: &'static str = "left-copies";
    /// A process that dies changes no file of the queue.
    const EVERY: Duration = Duration::from_secs(300);

    type Told = ();
    type Error = RunsError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.runs.folder().to_owned()]
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, RunsError> {
        for folder in self.runs.clear_left_copies()? {
            tracing::info!(folder = %folder.display(), "the copy of a run that was cut off is gone");
        }
        Ok(Vec::new())
    }
}
