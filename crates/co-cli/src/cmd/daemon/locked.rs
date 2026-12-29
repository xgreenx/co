//! The sessions whose commands start under the lock of macOS, those under the lock that closes reading alone, and those
//! under none, written down for the script that starts them.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_command::lock::{
    Lock,
    LockFolder,
    Readers,
};
use co_core::{
    Build,
    Home,
    MANAGER,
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

/// The ids of the members' sessions, by how their commands start.
#[derive(Default)]
struct Ids {
    /// Under the whole lock.
    held: BTreeSet<String>,
    /// Under the lock that closes reading alone.
    readers: BTreeSet<String>,
    /// Under none.
    free: BTreeSet<String>,
}

impl LockedSessions {
    /// The ids of each session of a member: the app's, and each Claude conversation the member runs, ran last or joined
    /// with. Of a free member only the app's and the present conversation are free, and the others are a reader's. The
    /// table alone says who is free, a manager too. Members are the staff, each by its role there, and the managers whom
    /// an open task alone names.
    fn ids(&self, lock: &Lock) -> Result<Ids, Refusal> {
        let directory = self.staff.members()?.directory;
        let records = SessionRecords(self.home.claude_sessions())
            .all()
            .map_err(Refusal::of)?;
        let ringer =
            RingState::read(&RingState::file(&self.home)).map_err(Refusal::of)?;
        let mut sorted = Ids::default();
        let staff = directory.staff.iter();
        let staff = staff.map(|(member, role)| (member, role.as_str()));
        let managers = directory.roles.get(MANAGER).into_iter().flatten();
        let of_tasks = managers
            .filter(|member| !directory.staff.contains_key(*member))
            .map(|member| (member, MANAGER));
        for (member, role) in staff.chain(of_tasks) {
            let name = directory.names.get(member).unwrap_or(member);
            let current = ringer
                .current(&records, &directory, member)
                .map(|id| id.to_string());
            let mut ids = BTreeSet::from([member.clone()]);
            ids.extend(current.clone());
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
            let is_free = |readers: &Readers| {
                readers
                    .who
                    .as_ref()
                    .is_some_and(|who| !who.holds(name, role))
            };
            if lock.who.holds(name, role) {
                sorted.held.append(&mut ids);
            } else if lock.readers.as_ref().is_some_and(is_free) {
                // A conversation that joined may be anybody's, so none is free by that.
                let own = current.filter(|id| !directory.aliases.contains_key(id));
                let free: BTreeSet<_> = own.into_iter().chain([member.clone()]).collect();
                ids.retain(|id| !free.contains(id));
                sorted.readers.append(&mut ids);
                sorted.free.extend(free);
            } else if lock.readers.is_some() {
                sorted.readers.append(&mut ids);
            }
        }
        Ok(sorted)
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

    /// Writes each list whole. Where a source does not read, the last one stands: nobody's lock comes off by a fault.
    fn pass(&mut self, (): &mut (), _now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let shell = ShellToml::of(&Build::at(self.build.clone())).map_err(Refusal::of)?;
        if let Some(lock) = shell.lock {
            let Ids {
                held,
                mut readers,
                free,
            } = self.ids(&lock)?;
            // Without `[lock.readers]` nobody stands on the readers' list. With it the held stand there too, where a
            // session on both is held whole: whoever moves between the two locks stands on one list at least between
            // the writes. The free are written between the two, so whoever is held from now on is free no more by then.
            if lock.readers.is_some() {
                readers.extend(held.iter().cloned());
            }
            let folder = LockFolder::of(&self.home).map_err(Refusal::of)?;
            folder
                .readers(readers.iter().map(String::as_str))
                .map_err(Refusal::of)?;
            folder
                .free(free.iter().map(String::as_str))
                .map_err(Refusal::of)?;
            folder
                .sessions(held.iter().map(String::as_str))
                .map_err(Refusal::of)?;
        }
        Ok(Vec::new())
    }
}
