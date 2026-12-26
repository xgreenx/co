use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::serves::Serves;
use crate::cmd::update::duties::OldRehearsals;

impl Starting<'_> {
    /// Starts [`OldRehearsals`], for the company's daemon on macOS alone, where rehearsals run.
    pub(crate) fn old_rehearsals(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if cfg!(target_os = "macos") && daemon.serves == Serves::Company {
            self.start(OldRehearsals::of(&daemon.home))?;
        }
        Ok(())
    }
}
