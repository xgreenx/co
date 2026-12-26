//! What each standing member does now, as the watcher's duties read it.

use std::{
    collections::HashMap,
    sync::Mutex,
};

use co_core::{
    At,
    Refusal,
    SessionsError,
    StaffRow,
    Whole as _,
};
use co_page::members::AtLimit;
use co_staff::staff::Standings;
use co_watch::{
    ring::Processes as _,
    rowfree::Limits,
    unbegun::Attendance,
};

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
        let records = self
            .present
            .0
            .records
            .all()
            .inspect_err(unread)
            .unwrap_or_default();
        let live = records
            .0
            .iter()
            .filter(|one| one.runs_for(&member.session) && one.alive());
        let mut conversations =
            live.filter_map(|one| one.session_id.as_deref()?.parse().ok());
        conversations.any(|conversation| self.machine.limited(&conversation))
    }
}

/// [`AtLimits`] for the owner's page, which asks far more often than a duty: it reads a member's transcript once for
/// each time that the member came to rest.
pub struct RestingAtLimits {
    /// Reads the transcripts.
    limits: AtLimits,
    /// What the last read of each member said, by its session, with the moment it rests since.
    read: Mutex<HashMap<String, (At, bool)>>,
}

impl RestingAtLimits {
    /// None of the members that `limits` tells of is read yet.
    pub fn of(limits: AtLimits) -> RestingAtLimits {
        RestingAtLimits {
            limits,
            read: Mutex::default(),
        }
    }
}

impl AtLimit for RestingAtLimits {
    fn limited(&self, member: &StaffRow) -> bool {
        let Some(since) = member.since else {
            return self.limits.limited(member);
        };
        let known = self.read.lock().whole().get(&member.session).copied();
        if let Some((_, limited)) = known.filter(|(at, _)| *at == since) {
            return limited;
        }
        let limited = self.limits.limited(member);
        let mut read = self.read.lock().whole();
        read.insert(member.session.clone(), (since, limited));
        limited
    }
}
