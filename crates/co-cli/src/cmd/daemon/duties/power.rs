use co_core::{Refusal, System};
use co_watch::power::{Pmset, Power};

use crate::cmd::daemon::common::Common;
use crate::cmd::daemon::serves::Serves;

use super::Starting;

impl Starting<'_> {
    /// Starts [`Power`], for the company's daemon on macOS alone.
    pub fn power(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        if cfg!(target_os = "macos") && daemon.serves == Serves::Company {
            let supply = Pmset {
                runner: System::default(),
            };
            self.start(Power { supply })?;
        }
        Ok(())
    }
}
