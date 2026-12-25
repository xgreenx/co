//! What each standing member does now, as the watcher's duties read it.

use co_core::{Refusal, SessionsError, StaffRow};
use co_staff::staff::Standings;
use co_watch::ring::Processes as _;
use co_watch::rowfree::Limits;
use co_watch::unbegun::Attendance;

use crate::cmd::msg::ring::Machine;

/// The staff list's rows.
pub struct Present(pub Standings);

impl Attendance for Present {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        Ok(self.0.list()?.staff)
    }
}

/// The staff list's rows, and by their transcripts whom a plan's usage limit stopped.
pub struct AtLimits {
    /// The rows.
    pub present: Present,
    /// Reads the transcripts.
    pub machine: Machine,
}

impl Attendance for AtLimits {
    fn rows(&self) -> Result<Vec<StaffRow>, Refusal> {
        self.present.rows()
    }
}

impl Limits for AtLimits {
    /// None is where Claude Code's session records do not read.
    fn limited(&self, member: &StaffRow) -> bool {
        let unread = |error: &SessionsError| tracing::warn!(%error, "rowfree: no member counts as at its limit");
        let records = self.present.0.records.all().inspect_err(unread).unwrap_or_default();
        let live = records
            .0
            .iter()
            .filter(|one| one.runs_for(&member.session) && one.alive());
        let mut conversations = live.filter_map(|one| one.session_id.as_deref()?.parse().ok());
        conversations.any(|conversation| self.machine.limited(&conversation))
    }
}
