use std::sync::Arc;

use co_core::{
    Clock as _,
    Refusal,
};
use co_watch::costs::{
    Costs,
    Serving,
};

use super::Starting;
use crate::{
    cmd::daemon::common::Common,
    provenance::Provenance,
};

impl Starting<'_> {
    /// Starts [`Costs`].
    pub(crate) fn costs(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            github,
            program,
            staff,
            clock,
            ..
        } = self.common;
        let here = Provenance::here();
        self.start(Costs::of(
            Arc::clone(github),
            (&daemon.home, &daemon.id),
            Serving {
                version: here.to_string(),
                commit: here.commit().map(str::to_owned),
                program: program.clone(),
            },
            Arc::clone(staff),
            clock.now(),
        ))
    }
}
