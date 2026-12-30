//! Who is counted for a stop of a session: the standing members and the managers, each in its current conversation.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    path::PathBuf,
    time::SystemTime,
};

use co_core::{
    MANAGER,
    Sessions,
};
use co_session::{
    cuts::Staff,
    session::SessionId,
};
use co_store::roster::{
    Directory,
    Roster,
};
use co_watch::ring::RingState;
use jiff::Timestamp;

/// Those counted, and the conversation of each.
pub(crate) struct Counted {
    /// The standing members and the managers.
    pub(crate) members: BTreeSet<String>,
    /// Each one's current conversation; none for one without.
    pub(crate) sessions: HashMap<String, SessionId>,
}

impl Counted {
    /// Those of `directory`, each in the conversation that `state` and `records` name; `beside` them the conversations
    /// of members who are not counted.
    pub(crate) fn of(
        state: &RingState,
        records: &Sessions,
        directory: &Directory,
        beside: &[&str],
    ) -> Counted {
        let managers = directory.roles.get(MANAGER).into_iter().flatten();
        let members: BTreeSet<String> =
            directory.staff.keys().chain(managers).cloned().collect();
        let sessions = members
            .iter()
            .map(String::as_str)
            .chain(beside.iter().copied())
            .filter_map(|member| {
                Some((
                    member.to_owned(),
                    state.current(records, directory, member)?,
                ))
            })
            .collect();
        Counted { members, sessions }
    }

    /// The staff that a cut is judged over, with `roster`'s lifts: their transcripts lie in the folder `projects`, and
    /// `co` is the command that a summons names.
    pub(crate) fn staff(self, roster: &Roster, projects: PathBuf, co: String) -> Staff {
        let mut lifted: HashMap<String, SystemTime> = roster
            .lifted
            .iter()
            .map(|(member, at)| (member.clone(), SystemTime::from(Timestamp::from(*at))))
            .collect();
        // A stop from before the chat came to its conversation was of the chat that ran it then.
        for (member, running) in &roster.running {
            let since = SystemTime::from(Timestamp::from(running.since));
            let last = lifted.entry(member.clone()).or_insert(since);
            *last = since.max(*last);
        }
        Staff {
            projects,
            sessions: self.sessions,
            counted: self.members,
            lifted,
            co,
        }
    }
}
