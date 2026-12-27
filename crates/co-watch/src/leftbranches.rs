//! The branches that runs pushed for GitHub's macOS machines: a run takes its own away, unless its process died.

use std::{
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    CommandRunner,
    ConfigError,
};
use co_run::{
    Branches,
    GITHUB,
    Lanes,
    Runs,
    RunsError,
    Stays,
};
use jiff::Timestamp;

use crate::duty::{
    Duty,
    Tell,
};

/// The duty that deletes the branches whose run is over.
pub struct LeftBranches {
    /// The company's settings.
    pub build: Build,
    /// The queue.
    pub runs: Runs,
    /// The company's checkout, in which git starts.
    pub checkout: PathBuf,
    /// What runs git.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
}

/// Why branches stay.
#[derive(Debug, thiserror::Error)]
pub enum LeftError {
    /// The settings.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// The queue's folder.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// Git.
    #[error(transparent)]
    Git(#[from] Stays),
}

impl Duty for LeftBranches {
    const NAME: &'static str = "left-branches";
    /// A process that dies tells nobody, and a branch that stays costs nothing.
    const EVERY: Duration = Duration::from_secs(3600);

    type Told = ();
    type Error = LeftError;

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, LeftError> {
        self.runs.drop_unheard(now.into())?;
        let lanes = Lanes::if_there(&self.build)?;
        if let Some(leaves) = lanes.as_ref().and_then(Lanes::leaving) {
            let branches = Branches {
                leaves,
                github: GITHUB,
                clone: &self.checkout,
                runner: &*self.runner,
            };
            branches.clear(&self.runs)?;
        }
        Ok(Vec::new())
    }
}
