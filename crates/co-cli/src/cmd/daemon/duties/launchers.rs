use std::sync::Arc;

use co_core::{
    LauncherRoots,
    Refusal,
    System,
};
use co_watch::launchers::Launchers;

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`Launchers`], for the company's daemon on macOS alone.
    pub(crate) fn launchers(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if cfg!(target_os = "macos") && daemon.serves == Serves::Company {
            self.start(Launchers {
                roots: LauncherRoots::of(&daemon.home, Arc::new(System::default())),
                noted: false,
            })?;
        }
        Ok(())
    }
}
