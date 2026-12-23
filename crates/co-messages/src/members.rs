//! Who the daemon's callers and recipients are: the store's tasks and roster, read with no mailroom lock held, the
//! member each caller runs as, and the closed tasks each member still owes its answer on.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::time::Instant;

use co_core::company::OWNER_WORD;
use co_core::daemon::Caller;
use co_core::{Build, Callers, CompanySession, Pid, Refusal, Repo, TaskId};
use co_store::index::Index;
use co_store::roster::{Directory, FOLDER as ROSTER, Roster, Session};
use co_store::store::{CURRENT, JournalPlace, Journaled, Store};
use co_store::task::{Task, Tasks};
use co_sys::Process;

use crate::answer::{Asking, Identify};
use crate::awaited::{BlockerRef, OwnersBlocker};
use crate::msg::awaited::Blockers;
use crate::msg::traffic::Works;
use crate::queue::Owing;

/// Who a message can reach at one instant: the members the tasks and the roster name.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    /// The members.
    pub directory: Arc<Directory>,
}

/// Where the daemon reads who its callers and recipients are.
pub trait Staff: Send + Sync {
    /// Who a message can reach now.
    fn reach(&self) -> Result<Reach, Refusal>;
}

impl Staff for Store {
    /// The store's readable tasks and its roster, read again for each ask, so a member hired a moment ago counts.
    fn reach(&self) -> Result<Reach, Refusal> {
        let roster = Roster::of(self).map_err(Reach::unread)?;
        let listing = self.tasks().map_err(Reach::unread)?;
        Ok(Reach {
            directory: Arc::new(Directory::of(&listing.tasks, &roster)),
        })
    }
}

/// The store's staff kept between asks: each ask reads again only the task logs the store's journal names as written
/// since the ask before, and the roster when its file changed, so it counts a member hired a moment ago, as
/// a read of the whole store would, at the cost of a look at the journal. A log changed outside the store's writes
/// counts once a write to its task, or a journal the ask has not read, has it read again. An ask of the members while
/// another ask reads the store takes what the last finished members ask found, with no wait for that one.
/// [`KeptStaff::read`] lends the same tasks and roster to any other reader, so a daemon holds one fold of its store.
pub struct KeptStaff {
    store: Arc<Store>,
    kept: Mutex<Kept>,
    /// The members and the roster the last finished members ask found; none before the first.
    found: Mutex<Option<Members>>,
}

/// The members the tasks and the roster name, and the roster, as one members ask found them.
#[derive(Clone)]
pub struct Members {
    /// The members the tasks and the roster name.
    pub directory: Arc<Directory>,
    /// The roster.
    pub roster: Arc<Roster>,
}

/// What the asks so far read of the store.
#[derive(Default)]
struct Kept {
    index: Index,
    /// Where the last refresh stood in the store's journal; none before the first.
    place: Option<JournalPlace>,
    roster: Option<(Option<Seen>, Arc<Roster>)>,
    /// The members the index and the roster name; none once either changed.
    directory: Option<Arc<Directory>>,
}

/// A file as one look at it found it: a write appends to it, or puts another file in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
}

impl Seen {
    /// The file at `path`; none where there is none.
    fn of(path: &Path) -> io::Result<Option<Seen>> {
        match fs::metadata(path) {
            Ok(file) => Ok(Some(Seen {
                device: file.dev(),
                inode: file.ino(),
                length: file.len(),
                modified: (file.mtime(), file.mtime_nsec()),
            })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl KeptStaff {
    /// The staff of `store`, read whole at the first ask.
    pub fn of(store: Arc<Store>) -> KeptStaff {
        KeptStaff {
            store,
            kept: Mutex::default(),
            found: Mutex::default(),
        }
    }

    /// The store's folder.
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// The members and the roster as the store holds them now: each task log the journal names since the last look
    /// folded on from where the index left it, the roster read again when its file changed. The journal and a file are
    /// looked at before what they name is read. While another ask reads the store, the members and the roster the last
    /// finished members ask found, with no wait for that ask: a write is in the answer to every ask that starts after a
    /// members ask that read it finished. A write that [`KeptStaff::read`] took in reaches such an answer once a
    /// members ask has read the store again.
    pub fn members(&self) -> Result<Members, Refusal> {
        let mut kept = match self.kept.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                let found = self.found.lock().unwrap_or_else(PoisonError::into_inner).clone();
                match found {
                    Some(found) => return Ok(found),
                    None => self.kept.lock().unwrap_or_else(PoisonError::into_inner),
                }
            }
        };
        kept.refresh(&self.store)?;
        let roster = kept.roster(&self.store)?;
        let Kept { index, directory, .. } = &mut *kept;
        let directory = match directory.as_ref() {
            Some(members) => Arc::clone(members),
            None => {
                let members = Arc::new(Directory::of(index.tasks(), &roster));
                *directory = Some(Arc::clone(&members));
                members
            }
        };
        let found = Members { directory, roster };
        *self.found.lock().unwrap_or_else(PoisonError::into_inner) = Some(found.clone());
        Ok(found)
    }

    /// What `read` takes from the tasks and the roster as the store holds them now, refreshed as [`KeptStaff::members`]
    /// refreshes them. It runs with the staff locked, so every other read waits for it.
    pub fn read<T>(&self, read: impl FnOnce(&Index, &Roster) -> T) -> Result<T, Refusal> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.refresh(&self.store)?;
        let roster = kept.roster(&self.store)?;
        Ok(read(&kept.index, &roster))
    }
}

/// The open blockers to the owner in the tasks a [`KeptStaff`] keeps.
pub struct KeptBlockers {
    /// The tasks and who is on them.
    pub staff: Arc<KeptStaff>,
    /// Names the tasks whose texts stay with their members.
    pub build: Build,
}

impl Blockers for KeptBlockers {
    fn to_owner(&self, reader: &Asking) -> Result<Vec<OwnersBlocker>, Refusal> {
        let closed = self.build.closed_tasks().map_err(|e| Refusal::new(e.to_string()))?;
        let Members { directory, .. } = self.staff.members()?;
        let reader = Session {
            id: reader.member.as_str().to_owned(),
            claude: None,
        };
        self.staff.read(|index, _| {
            let mut blockers = Vec::new();
            for task in index.tasks().filter(|task| task.open()) {
                let told = directory.shows(task, &reader, &closed);
                for (id, raised) in &task.blockers {
                    if raised.body.to != OWNER_WORD || task.resolutions.contains_key(id) {
                        continue;
                    }
                    let words = told.then_some(&raised.body);
                    blockers.push(OwnersBlocker {
                        blocker: BlockerRef {
                            task: task.id.parse().map_err(|e| Refusal::new(format!("{}: {e}", task.id)))?,
                            id: id.clone(),
                        },
                        what: words.map(|body| body.what.clone()),
                        recommend: words.map(|body| body.recommend.clone()).unwrap_or_default(),
                        since: raised.at,
                        details: words.and_then(|body| body.details.clone()),
                    });
                }
            }
            Ok(blockers)
        })?
    }
}

impl Kept {
    /// Takes in each task log of `store` the journal names since the last look; when the journal is not the one the
    /// last look read, each log, dropping each task whose folder is gone.
    fn refresh(&mut self, store: &Store) -> Result<(), Refusal> {
        let (journaled, place) = store.journaled(self.place).map_err(Reach::unread)?;
        let ids: BTreeSet<String> = match journaled {
            Journaled::Nothing => BTreeSet::new(),
            Journaled::Tasks(ids) => ids,
            Journaled::Any => {
                let folders = store.folders().map_err(Reach::unread)?;
                let kept = self.index.tasks().map(|task| task.id.clone());
                let broken = self.index.broken().keys().cloned();
                folders
                    .into_iter()
                    .filter(|name| Task::is_id(name))
                    .chain(kept)
                    .chain(broken)
                    .collect()
            }
        };
        for id in &ids {
            self.index.update(store, id).map_err(Reach::unread)?;
        }
        if !ids.is_empty() {
            self.directory = None;
        }
        self.place = Some(place);
        Ok(())
    }

    /// The roster of `store`, read again when its file changed since the last look.
    fn roster(&mut self, store: &Store) -> Result<Arc<Roster>, Refusal> {
        let file = store.root().join(ROSTER).join(CURRENT);
        let now = Seen::of(&file).map_err(|e| Reach::unread(format!("{}: {e}", file.display())))?;
        match self.roster.as_ref() {
            Some((at, read)) if *at == now => Ok(Arc::clone(read)),
            _ => {
                let read = Arc::new(Roster::of(store).map_err(Reach::unread)?);
                self.roster = Some((now, Arc::clone(&read)));
                self.directory = None;
                Ok(read)
            }
        }
    }
}

impl Owing for KeptStaff {
    /// Each closed task whose close left `member` owing its answer and whose log holds none since, in the index's
    /// order.
    fn learned(&self, member: &str) -> Result<Vec<TaskId>, Refusal> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.refresh(&self.store)?;
        let owed = kept.index.tasks().filter(|task| task.left_owing(member));
        owed.map(|task| {
            let unread = |error| Refusal::new(format!("the daemon cannot read a closed task's id: {error}"));
            task.id.parse().map_err(unread)
        })
        .collect()
    }
}

impl Works for KeptStaff {
    /// A task whose id is none, or a repository that is no `owner/name`, is left out.
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal> {
        self.read(|index, _| {
            let of = |task: &Task| {
                let repos = task.repos.iter().filter_map(|repo| repo.parse().ok());
                Some((task.id.parse().ok()?, repos.collect()))
            };
            index.tasks().filter_map(of).collect()
        })
    }
}

impl Staff for KeptStaff {
    fn reach(&self) -> Result<Reach, Refusal> {
        let Members { directory, .. } = self.members()?;
        Ok(Reach { directory })
    }
}

impl Reach {
    fn unread(error: impl fmt::Display) -> Refusal {
        Refusal::new(format!("the daemon cannot read the staff: {error}"))
    }

    /// The asking member a session runs as, by its own id or a Claude session that joined as it.
    pub fn asking(&self, session: &Session) -> Result<Asking, Refusal> {
        let member = self.directory.member(session).ok_or_else(|| {
            self.directory.left(&session.id).map_or_else(
                || {
                    Refusal::new(format!(
                        "session {} is no member of any task, so it has no inbox.",
                        session.id
                    ))
                },
                |left| left.refusal(),
            )
        })?;
        let member: CompanySession = member
            .parse()
            .map_err(|e| Refusal::new(format!("member {member} has no session id: {e}")))?;
        Ok(Asking {
            name: self.directory.name_of(&member),
            member,
            session: session
                .id
                .parse()
                .map_err(|e| Refusal::new(format!("session {} has no session id: {e}", session.id)))?,
        })
    }
}

/// Names a caller's member: the Claude Code session above its process, as Claude Code's records name it, else the
/// harness member whose launcher launchd runs above it, then the member that session runs as. The kernel names the
/// process, so a caller cannot pose as another member by its variables.
pub struct Walk {
    callers: Callers,
    staff: Arc<dyn Staff>,
}

impl Walk {
    /// A walk over `callers`, naming members from `staff`.
    pub fn of(callers: Callers, staff: Arc<dyn Staff>) -> Walk {
        Walk { callers, staff }
    }
}

impl Identify for Walk {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        let began = Instant::now();
        let (id, claude) = self.callers.session(&Pid(caller.pid).ancestors()).ok_or_else(|| {
            Refusal::new("no Claude Code process runs above the caller: run co inside a Claude Code session")
        })?;
        // The chain just read is the caller's only while its pid still holds the version its audit token named: a pid
        // that another process took since the connect holds another.
        if Process(caller.pid).version() != Some(caller.pid_version) {
            return Err(Refusal::new(format!(
                "the asking process {} ended before the daemon named it: ask again",
                caller.pid
            )));
        }
        let walked = began.elapsed();
        let asking = self.staff.reach()?.asking(&Session { id, claude });
        tracing::debug!(
            pid = caller.pid,
            walk_ms = walked.as_millis(),
            reach_ms = (began.elapsed() - walked).as_millis(),
            "co daemon: named a caller"
        );
        asking
    }
}
