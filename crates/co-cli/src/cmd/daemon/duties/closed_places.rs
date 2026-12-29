use co_core::Refusal;

use super::Starting;
use crate::cmd::daemon::{
    BUILD,
    closedplaces::ClosedPlaces,
    common::Common,
};

impl Starting<'_> {
    /// Starts [`ClosedPlaces`].
    pub(crate) fn closed_places(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let closed = ClosedPlaces {
            build: daemon.main.join(BUILD),
            home: daemon.home.clone(),
            state: daemon.home.state_dir(&daemon.id),
            walk: None,
        };
        self.start(closed)
    }
}
