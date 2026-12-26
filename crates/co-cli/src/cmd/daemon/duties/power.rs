use co_core::{
    Refusal,
    System,
};
use co_watch::power::{
    Pmset,
    Power,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    serves::Serves,
};

impl Starting<'_> {
    /// Starts [`Power`], for the company's daemon on macOS alone.
    pub(crate) fn power(&mut self) -> Result<(), Refusal> {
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
