//! The sessions whose commands start under the lock of macOS, written down for the script that starts them.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_command::lock::{
    LockFolder,
    LockedMembers,
};
use co_core::{
    Build,
    Home,
    Refusal,
    SessionRecords,
};
use co_messages::members::KeptStaff;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    ring::RingState,
};
use jiff::Timestamp;

use crate::cmd::hook::shelltoml::{
    FILE,
    ShellToml,
};

/// How long after a look the next one is, where neither the table nor a session's record changed: a member hired
/// into a session that runs already changes neither.
const EVERY: Duration = Duration::from_secs(60);

/// The duty that keeps the list.
pub struct LockedSessions {
    /// The `build` folder of the company's checkout.
    pub build: PathBuf,
    /// The home the lock's files, Claude Code's session records and the ringer's state are in.
    pub home: Home,
    /// The company's members.
    pub staff: Arc<KeptStaff>,
}

impl LockedSessions {
    /// The ids of each session of a member `who` holds: the app's, and each Claude conversation it runs, ran last or
    /// joined with. The table alone says who is free, a manager too.
    fn ids(&self, who: &LockedMembers) -> Result<BTreeSet<String>, Refusal> {
        let directory = self.staff.members()?.directory;
        let records = SessionRecords(self.home.claude_sessions())
            .all()
            .map_err(Refusal::of)?;
        let ringer =
            RingState::read(&RingState::file(&self.home)).map_err(Refusal::of)?;
        let mut ids = BTreeSet::new();
        for (member, role) in &directory.staff {
            let name = directory.names.get(member).unwrap_or(member);
            if !who.holds(name, role) {
                continue;
            }
            ids.insert(member.clone());
            ids.extend(
                ringer
                    .current(&records, &directory, member)
                    .map(|id| id.to_string()),
            );
            let joined = directory
                .aliases
                .iter()
                .filter(|(_, runs_as)| *runs_as == member);
            ids.extend(joined.map(|(conversation, _)| conversation.clone()));
            let ran = records.0.iter().filter(|record| record.runs_for(member));
            ids.extend(
                ran.flat_map(|record| record.conversations())
                    .map(str::to_owned),
            );
        }
        Ok(ids)
    }
}

impl Duty for LockedSessions {
    const NAME: &'static str = "locked sessions";
    const EVERY: Duration = EVERY;
    type Told = ();
    type Error = Refusal;

    /// A company without the table has its folder followed, so that the table is read as soon as it is there.
    fn follows(&self) -> Vec<PathBuf> {
        let table = self.build.join(FILE);
        let table = if table.exists() {
            table
        } else {
            self.build.clone()
        };
        vec![table, self.home.claude_sessions()]
    }

    /// Writes the list whole. Where a source does not read, the last one stands: nobody's lock comes off by a fault.
    fn pass(&mut self, (): &mut (), _now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let shell = ShellToml::of(&Build::at(self.build.clone())).map_err(Refusal::of)?;
        if let Some(lock) = shell.lock {
            let ids = self.ids(&lock.who)?;
            LockFolder::of(&self.home)
                .and_then(|folder| folder.sessions(ids.iter().map(String::as_str)))
                .map_err(Refusal::of)?;
        }
        Ok(Vec::new())
    }
}
