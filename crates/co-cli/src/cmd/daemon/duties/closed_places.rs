use co_core::Refusal;

use crate::cmd::daemon::closedplaces::ClosedPlaces;
use crate::cmd::daemon::common::Common;

use super::Starting;

impl Starting<'_> {
    /// Starts [`ClosedPlaces`].
    pub fn closed_places(&mut self) -> Result<(), Refusal> {
        let Common { daemon, .. } = self.common;
        let closed = ClosedPlaces {
            main: daemon.main.clone(),
            home: daemon.home.clone(),
            state: daemon.home.state_dir(&daemon.id),
            walk: None,
        };
        self.start(closed)
    }
}
