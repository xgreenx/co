//! The sessions whose commands start under the lock of macOS, written down for the script that starts them.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use co_command::lock::{LockFolder, LockedMembers};
use co_core::{Build, Home, MANAGER, Refusal, SessionRecords};
use co_messages::members::KeptStaff;
use co_watch::duty::{Duty, Tell};
use co_watch::ring::RingState;
use jiff::Timestamp;

use crate::cmd::hook::repaired::{FILE, ShellToml};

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
    /// joined with. Never one of a manager.
    fn ids(&self, who: &LockedMembers) -> Result<BTreeSet<String>, Refusal> {
        let directory = self.staff.members()?.directory;
        let records = SessionRecords(self.home.claude_sessions()).all().map_err(Refusal::of)?;
        let ringer = RingState::read(&RingState::file(&self.home)).map_err(Refusal::of)?;
        let managers = directory.roles.get(MANAGER);
        let mut ids = BTreeSet::new();
        for (member, role) in &directory.staff {
            let manages = role == MANAGER || managers.is_some_and(|managers| managers.contains(member));
            let name = directory.names.get(member).unwrap_or(member);
            if manages || !who.holds(name) {
                continue;
            }
            ids.insert(member.clone());
            ids.extend(ringer.current(&records, &directory, member).map(|id| id.to_string()));
            let joined = directory.aliases.iter().filter(|(_, runs_as)| *runs_as == member);
            ids.extend(joined.map(|(conversation, _)| conversation.clone()));
            let ran = records.0.iter().filter(|record| record.runs_for(member));
            ids.extend(ran.flat_map(|record| record.conversations()).map(str::to_owned));
        }
        Ok(ids)
    }
}

impl Duty for LockedSessions {
    const NAME: &'static str = "locked sessions";
    type Told = ();
    type Error = Refusal;

    fn every(&self, _now: Timestamp) -> Duration {
        EVERY
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.build.join(FILE), self.home.claude_sessions()]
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
