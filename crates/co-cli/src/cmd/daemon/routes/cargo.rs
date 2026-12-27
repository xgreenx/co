//! The copies of each toolchain's cargo that a session starts for the light commands.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::Refusal;
use co_messages::answer::{
    Answer,
    Asking,
    Served,
};
use co_run::{
    KeptCargo,
    LayRoute,
    Toolchain,
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

/// The daemon's copies, which it alone writes.
struct Laying(KeptCargo);

impl Answer<LayRoute> for Laying {
    fn answer(&self, _: &Asking, toolchain: Toolchain) -> Result<PathBuf, Refusal> {
        Ok(self.0.lay(&toolchain)?)
    }
}

impl Common<'_> {
    /// The handler that lays a toolchain's copy of cargo.
    pub fn cargo(&self) -> Handlers {
        let state = self.daemon.home.state_dir(&self.daemon.id);
        let laying = Laying(KeptCargo::of(&self.daemon.home, &state));
        vec![Arc::new(Served::<LayRoute, _>::of(
            laying,
            self.identify.clone(),
        ))]
    }
}
