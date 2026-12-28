//! Staff members and their sessions.

use std::sync::Arc;

use co_core::{
    Attendance,
    IdError,
    Limit,
    Presence,
    Refuses,
    SessionRecords,
    SessionsError,
    StaffList,
    StaffRoute,
    StaffRow,
    Wakes,
    daemon::Serves,
};
use co_messages::{
    messages::room::Room,
    msg::stamps::Stamps,
};
use co_store::{
    roster::{
        Member,
        Rest,
        RosterError,
        STARTED,
        StartedPrograms,
    },
    settings::Settings,
    store::ReadStore,
};
use thiserror::Error;

use crate::harness::Launchers;

/// Why the staff list cannot be told.
#[derive(Debug, Error)]
pub enum StandingsError {
    /// The roster does not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// Claude Code's session records do not read, so a member that works would show as down.
    #[error(transparent)]
    Sessions(#[from] SessionsError),
}

impl Refuses for StandingsError {}

/// The staff list the daemon answers: the standing members from the store's roster, each one's unread count from the
/// mailroom, and its state by its live Claude Code sessions and the watcher's wakes, or by its launcher in another
/// harness. A member its limits keep off is `off`, and nothing waits on it: its unread count is 0.
pub struct Standings {
    /// The store whose roster names the staff.
    pub store: Arc<ReadStore>,
    /// The mailroom the unread counts come from.
    pub room: Arc<Room>,
    /// Claude Code's record of each session.
    pub records: SessionRecords,
    /// The watcher's wake results.
    pub wakes: Wakes,
    /// The launchers of the members that run another vendor's program.
    pub launchers: Launchers,
    /// The programs of the members that somebody started in a terminal.
    pub started: StartedPrograms,
    /// What the members never take.
    pub settings: Settings,
    /// Which settings their sessions run with.
    pub stamps: Arc<Stamps>,
}

impl Standings {
    /// Up while the program that `co start` recorded for `name` runs.
    fn started(&self, name: &str) -> Presence {
        let running = name.parse().map_err(|error: IdError| error.to_string());
        let running = running.and_then(|name| {
            self.started
                .running(&name)
                .map_err(|error| error.to_string())
        });
        match running {
            Ok(Some(_)) => Presence::Idle,
            Ok(None) => Presence::Down,
            Err(error) => {
                tracing::warn!(name, %error, "co_staff::staff::Standings::started: the member's program is not known");
                Presence::Down
            }
        }
    }

    /// The list now: by role, then name.
    pub fn list(&self) -> Result<StaffList, StandingsError> {
        let roster = self.store.roster()?;
        let sessions = self.records.all()?;
        let mut members: Vec<&Member> = roster.members().iter().collect();
        members.sort_by(|a, b| (&a.role, &a.name).cmp(&(&b.role, &b.name)));
        let unread: Vec<usize> = self.room.read(|mailroom| {
            members
                .iter()
                .map(|member| mailroom.inbox(&member.session).unread().count())
                .collect()
        });
        let limits = &self.settings.now().limits;
        let now = self.stamps.now();
        let older = now.map(|now| self.stamps.others(&now)).unwrap_or_default();
        let staff = members
            .into_iter()
            .zip(unread)
            .map(|(member, unread)| {
                let woke = self.wakes.woken_at(&member.session);
                let off = limits.off(&member.name).is_some();
                let untimed = |state| Attendance { state, since: None };
                let Attendance { state, since } = if off {
                    untimed(Presence::Off)
                } else if member.harness == STARTED {
                    untimed(self.started(&member.name))
                } else if member.is_launched() {
                    untimed(self.launchers.state(&member.name))
                } else {
                    sessions.attendance(&member.session, |r| r.alive(), woke.is_some())
                };
                StaffRow {
                    session: member.session.clone(),
                    name: member.name.clone(),
                    role: member.role.clone(),
                    hired: member.hired.to_string(),
                    state,
                    since,
                    unread: if off { 0 } else { unread },
                    woke: woke.map(|at| at.to_string()),
                    limits: limits
                        .of(&member.name)
                        .map(Limit::to_string)
                        .chain(roster.rest_of(&member.name).map(Rest::to_string))
                        .collect(),
                    older_settings: older.keys().any(|name| name.as_str() == member.name),
                }
            })
            .collect();
        Ok(StaffList {
            v: StaffList::VERSION,
            staff,
        })
    }
}

impl Serves for Standings {
    type Route = StaffRoute;
    type Error = StandingsError;

    fn serve(&self, (): ()) -> Result<StaffList, StandingsError> {
        self.list()
    }
}
