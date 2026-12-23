//! What each standing member does now, as the duty over unbegun asks reads it.

use co_core::{Refusal, StaffRow};
use co_staff::staff::Standings;
use co_watch::unbegun::Attendance;

/// The staff list's rows.
pub struct Present(pub Standings);

impl Attendance for Present {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.list()?.staff)
    }
}
