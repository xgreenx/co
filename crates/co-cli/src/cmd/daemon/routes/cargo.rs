//! The copies of each toolchain's cargo and of forge that a session starts for the light commands.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Refusal,
    Whole as _,
};
use co_messages::answer::{
    Answer,
    Asking,
    Served,
};
use co_run::{
    Kept,
    KeptPrograms,
    LayRoute,
};

use super::Handlers;
use crate::cmd::daemon::common::Common;

/// The daemon's copies, which it alone writes, one at a time: of two at once around an update of the original, the old
/// copy could end beside the stamp of the new one.
struct Laying(Mutex<KeptPrograms>);

impl Answer<LayRoute> for Laying {
    fn answer(&self, _: &Asking, kept: Kept) -> Result<PathBuf, Refusal> {
        Ok(self.0.lock().whole().lay(&kept)?)
    }
}

impl Common<'_> {
    /// The handler that lays the copy of a toolchain's cargo or of forge.
    pub fn cargo(&self) -> Handlers {
        let state = self.daemon.home.state_dir(&self.daemon.id);
        let laying = Laying(Mutex::new(KeptPrograms::of(&self.daemon.home, &state)));
        vec![Arc::new(Served::<LayRoute, _>::of(
            laying,
            self.identify.clone(),
        ))]
    }
}
