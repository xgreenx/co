//! Staff members and their sessions.

use std::sync::Arc;

use co_core::daemon::Serves;
use co_core::{Limit, Paused, SessionRecords, StaffLimits, StaffList, StaffRoute, StaffRow, Wakes};
use co_messages::messages::room::Room;
use co_store::roster::{CLAUDE, Member, Roster, RosterError};
use co_store::store::Store;
use jiff::Timestamp;

use crate::harness::Launchers;

/// The staff list the daemon answers: the standing members from the store's roster, each one's unread count from the
/// mailroom, and its state by its live Claude Code sessions and the watcher's wakes, or by its launcher in another
/// harness. A member its limits keep off is `off`, and nothing waits on it: its unread count is 0.
pub struct Standings {
    /// The store whose roster names the staff.
    pub store: Arc<Store>,
    /// The mailroom the unread counts come from.
    pub room: Arc<Room>,
    /// Claude Code's record of each session.
    pub records: SessionRecords,
    /// The watcher's wake results.
    pub wakes: Wakes,
    /// The launchers of the members in another harness.
    pub launchers: Launchers,
    /// What the members never take.
    pub limits: StaffLimits,
}

impl Standings {
    /// The list now: by role, then name.
    pub fn list(&self) -> Result<StaffList, RosterError> {
        let roster = Roster::of(&self.store)?;
        let sessions = self.records.all();
        let mut members: Vec<&Member> = roster.members().iter().collect();
        members.sort_by(|a, b| (&a.role, &a.name).cmp(&(&b.role, &b.name)));
        let unread: Vec<usize> = self.room.read(|mailroom| {
            members
                .iter()
                .map(|member| mailroom.inbox(&member.session).unread().count())
                .collect()
        });
        let staff = members
            .into_iter()
            .zip(unread)
            .map(|(member, unread)| {
                let woke = self.wakes.woken_at(&member.session);
                let pause = roster.paused.get(&member.name);
                let off = self.limits.off(&member.name).is_some();
                let state = match pause {
                    _ if off => "off".to_owned(),
                    Some(pause) => format!(
                        "paused until {} UTC",
                        Timestamp::from(pause.until).strftime("%Y-%m-%d %H:%M")
                    ),
                    None if member.harness != CLAUDE => self.launchers.state(&member.name).to_owned(),
                    None => sessions
                        .presence(&member.session, |r| r.alive(), woke.is_some())
                        .as_str()
                        .to_owned(),
                };
                StaffRow {
                    session: member.session.clone(),
                    name: member.name.clone(),
                    role: member.role.clone(),
                    hired: member.hired.to_string(),
                    state,
                    unread: if off { 0 } else { unread },
                    paused: pause.map(|pause| Paused {
                        until: pause.until.to_string(),
                        reason: pause.reason.clone(),
                    }),
                    woke: woke.map(|at| at.to_string()),
                    limits: self.limits.of(&member.name).map(Limit::to_string).collect(),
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
    type Error = RosterError;

    fn serve(&self, (): ()) -> Result<StaffList, RosterError> {
        self.list()
    }
}
