//! The copies of each toolchain's cargo and of forge that a session starts for the light commands.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Home,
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
use crate::cmd::{
    daemon::common::Common,
    hook::shelltoml::ShellToml,
};

/// The daemon's copies, which it alone writes, one at a time: of two at once around an update of the original, the old
/// copy could end beside the stamp of the new one.
struct Laying {
    turn: Mutex<()>,
    home: Home,
    state: PathBuf,
    /// The settings, which name the folder that holds forge.
    build: Build,
}

impl Answer<LayRoute> for Laying {
    fn answer(&self, _: &Asking, kept: Kept) -> Result<PathBuf, Refusal> {
        let turn = self.turn.lock().whole();
        let folders = ShellToml::folders(&self.build);
        let laid = KeptPrograms::of(&self.home, &self.state, folders).lay(&kept);
        drop(turn);
        Ok(laid?)
    }
}

impl Common<'_> {
    /// The handler that lays the copy of a toolchain's cargo or of forge.
    pub fn cargo(&self) -> Handlers {
        let laying = Laying {
            turn: Mutex::new(()),
            home: self.daemon.home.clone(),
            state: self.daemon.home.state_dir(&self.daemon.id),
            build: Build::at(self.daemon.main.join("build")),
        };
        vec![Arc::new(Served::<LayRoute, _>::of(
            laying,
            self.identify.clone(),
        ))]
    }
}
