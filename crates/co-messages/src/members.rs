//! Who the daemon's callers and recipients are: the store's tasks and roster, read with no mailroom lock held, the
//! member each caller runs as, and the closed tasks each member still owes its answer on.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
    sync::{
        Arc,
        Mutex,
        TryLockError,
    },
    time::Instant,
};

use co_core::{
    Build,
    CompanySession,
    FileStamp,
    Pid,
    Refusal,
    Repo,
    RoleNames,
    TaskId,
    Whole as _,
    daemon::Caller,
};
use co_store::{
    index::Index,
    roster::{
        Callers,
        Directory,
        Roster,
        Session,
    },
    store::ReadStore,
    task::{
        Task,
        Tasks,
    },
};
use co_sys::Process;

use crate::{
    answer::{
        Asking,
        Identify,
    },
    awaited::{
        BlockerRef,
        OwnersBlocker,
    },
    msg::{
        acted::{
            Acts,
            OwedAct,
        },
        awaited::Blockers,
        traffic::Works,
    },
    queue::Owing,
};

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

impl Staff for ReadStore {
    /// The store's readable tasks and its roster, read again for each ask, so a member hired a moment ago counts.
    fn reach(&self) -> Result<Reach, Refusal> {
        let roster = self.roster().map_err(Reach::unread)?;
        let listing = self.tasks().map_err(Reach::unread)?;
        Ok(Reach {
            directory: Arc::new(Directory::of(listing.iter(), &roster)),
        })
    }
}

/// The store's staff kept between asks: an ask takes the store's index anew once the store's journal changed, and the
/// roster when its file changed, so it counts a member hired a moment ago, as a read of the whole store would, at
/// the cost of a look at the journal. A log changed outside the store's writes counts at the first ask after the next
/// write. An ask of the members while another ask reads the store takes what the last finished members ask found, with
/// no wait for that one. [`KeptStaff::read`] lends the same tasks and roster to any other reader; the tasks are those
/// of the store's index, so a daemon holds one fold of its store.
pub struct KeptStaff {
    store: Arc<ReadStore>,
    called: RoleNames,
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
    /// The store's own index, as the last look took it.
    index: Arc<Index>,
    /// How the store's journal stood at the last look; none before the first.
    written: Option<Option<FileStamp>>,
    /// The store's own roster, as the last look took it.
    roster: Arc<Roster>,
    /// The members the index and the roster name; none once either changed.
    directory: Option<Arc<Directory>>,
}

impl KeptStaff {
    /// The staff of `store`, read whole at the first ask.
    pub fn of(store: Arc<ReadStore>) -> KeptStaff {
        KeptStaff {
            store,
            called: RoleNames::default(),
            kept: Mutex::default(),
            found: Mutex::default(),
        }
    }

    /// This staff, in a company that calls its roles as `called` says.
    pub fn calling(self, called: RoleNames) -> KeptStaff {
        KeptStaff { called, ..self }
    }

    /// The store that the staff stands in.
    pub fn store(&self) -> &Arc<ReadStore> {
        &self.store
    }

    /// The store's folder.
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// The members and the roster as the store holds them now: the store's index taken anew when the journal
    /// changed since the last look, the roster read again when its file changed. The journal and a file are
    /// looked at before what they name is read. While another ask reads the store, the members and the roster the last
    /// finished members ask found, with no wait for that ask: a write is in the answer to every ask that starts after a
    /// members ask that read it finished. A write that [`KeptStaff::read`] took in reaches such an answer once a
    /// members ask has read the store again.
    pub fn members(&self) -> Result<Members, Refusal> {
        let mut kept = match self.kept.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(poisoned)) => Err(poisoned).whole(),
            Err(TryLockError::WouldBlock) => {
                let found = self.found.lock().whole().clone();
                match found {
                    Some(found) => return Ok(found),
                    None => self.kept.lock().whole(),
                }
            }
        };
        kept.refresh(&self.store)?;
        let roster = kept.roster(&self.store)?;
        let Kept {
            index, directory, ..
        } = &mut *kept;
        let directory = match directory.as_ref() {
            Some(members) => Arc::clone(members),
            None => {
                let members = Arc::new(
                    Directory::of(index.tasks(), &roster).calling(self.called.clone()),
                );
                *directory = Some(Arc::clone(&members));
                members
            }
        };
        let found = Members { directory, roster };
        *self.found.lock().whole() = Some(found.clone());
        Ok(found)
    }

    /// What `read` takes from the tasks and the roster as the store holds them now, refreshed as [`KeptStaff::members`]
    /// refreshes them. It runs with the staff locked, so every other read waits for it.
    pub fn read<T>(&self, read: impl FnOnce(&Index, &Roster) -> T) -> Result<T, Refusal> {
        let mut kept = self.kept.lock().whole();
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
        let closed = self.build.closed_tasks()?;
        let Members { directory, .. } = self.staff.members()?;
        let reader = Session {
            id: reader.member.as_str().to_owned(),
            claude: None,
        };
        self.staff.read(|index, _| {
            let mut blockers = Vec::new();
            for task in index.tasks().filter(|task| task.open()) {
                let told = directory.shows(task, &reader, &closed);
                for raised in task.owners_blockers() {
                    let words = told.then_some(&raised.body);
                    blockers.push(OwnersBlocker {
                        blocker: BlockerRef {
                            task: task
                                .id
                                .parse()
                                .map_err(|e| Refusal::new(format!("{}: {e}", task.id)))?,
                            id: raised.body.id.clone(),
                        },
                        what: words.map(|body| body.what.clone()),
                        recommend: words
                            .map(|body| body.recommend.clone())
                            .unwrap_or_default(),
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
    /// Takes the index of `store` as it is now when the journal changed since the last look, or where there is none.
    fn refresh(&mut self, store: &ReadStore) -> Result<(), Refusal> {
        let written = store.written().map_err(Reach::unread)?;
        if written.is_some() && self.written.as_ref() == Some(&written) {
            return Ok(());
        }
        let index = store.index().map_err(Reach::unread)?;
        if !Arc::ptr_eq(&index, &self.index) {
            self.index = index;
            self.directory = None;
        }
        self.written = Some(written);
        Ok(())
    }

    /// The roster of `store`, as its file stands now.
    fn roster(&mut self, store: &ReadStore) -> Result<Arc<Roster>, Refusal> {
        let roster = store.roster().map_err(Reach::unread)?;
        if !Arc::ptr_eq(&roster, &self.roster) {
            self.roster = Arc::clone(&roster);
            self.directory = None;
        }
        Ok(roster)
    }
}

impl Owing for KeptStaff {
    /// Each closed task whose close left `member` owing its answer and whose log holds none since, in the index's
    /// order.
    fn learned(&self, member: &str) -> Result<Vec<TaskId>, Refusal> {
        let mut kept = self.kept.lock().whole();
        kept.refresh(&self.store)?;
        let owed = kept.index.tasks().filter(|task| task.left_owing(member));
        owed.map(|task| {
            let unread = |error| {
                Refusal::new(format!(
                    "the daemon cannot read a closed task's id: {error}"
                ))
            };
            task.id.parse().map_err(unread)
        })
        .collect()
    }

    fn acts(&self, owed: &[OwedAct]) -> Result<Acts, Refusal> {
        self.read(|index, _| Acts::of(index, owed))
    }
}

impl Works for KeptStaff {
    /// A task whose id is none is left out.
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal> {
        self.read(|index, _| {
            let of = |task: &Task| Some((task.id.parse().ok()?, task.repos.clone()));
            index.tasks().filter_map(of).collect()
        })
    }

    fn held(&self) -> Result<BTreeSet<Repo>, Refusal> {
        let tasks: Vec<Arc<Task>> = self.read(|index, _| {
            let held = |task: &Arc<Task>| task.open() && !task.row_takes.is_empty();
            index.shared().into_iter().filter(held).collect()
        })?;
        let mut repos = BTreeSet::new();
        for task in tasks {
            let rows = self.store.plan(&task.id).map_err(Refusal::of)?.open_rows();
            let taken = rows.iter().filter_map(|row| task.take_of(row));
            repos.extend(taken.flat_map(|take| take.repos.iter().cloned()));
        }
        Ok(repos)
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
        let member: CompanySession = member.parse().map_err(|e| {
            Refusal::new(format!("member {member} has no session id: {e}"))
        })?;
        Ok(Asking {
            name: self.directory.name_of(&member),
            member,
            session: session.id.parse().map_err(|e| {
                Refusal::new(format!("session {} has no session id: {e}", session.id))
            })?,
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
        // The chain just read is the caller's only while its pid still holds the version the kernel named: a pid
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

    fn conversation(&self, caller: &Caller, roster: &Roster) -> Option<String> {
        let chain = Pid(caller.pid).ancestors();
        // As for its member: the pid may be another process's by now.
        let same = Process(caller.pid).version() == Some(caller.pid_version);
        let named = roster.conversation(&self.callers.records, &chain);
        named.filter(|_| same)
    }
}
