//! The changes no message tells of: a write to the store, a member's session that starts, turns or ends, an edit of what
//! the owner's page never shows, and a machine that goes quiet or back. The kernel reports each as it happens, and the room counts it.

use std::{
    collections::BTreeMap,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread::{
        self,
        JoinHandle,
    },
};

use co_core::{
    FileStamp,
    Pid,
    SessionRecord,
    SessionRecords,
};
use co_messages::messages::room::{
    Part,
    Room,
};

use crate::{
    kernel::Kernel,
    watcher::Input,
};

/// What tells the thread to stop.
const STOP: Input = Input::Stopped("moves");

/// Where the parts' changes show.
pub struct Sources {
    /// The store's journal, which every write adds a line to; none for a store without a work tree.
    pub journal: Option<PathBuf>,
    /// The list of what the owner's page never shows, there or not.
    pub list: PathBuf,
    /// The file that keeps the builds quiet while it stands; none for a company whose settings name none.
    pub quiet: Option<PathBuf>,
    /// Claude Code's records of its sessions, which it rewrites in place.
    pub sessions: SessionRecords,
}

/// The thread that follows [`Sources`] and counts each change in the room. Dropped, it stops. However it ends, the room
/// knows from then on that these changes go uncounted.
pub struct Moves {
    inputs: Sender<Input>,
    thread: Option<JoinHandle<()>>,
}

impl Moves {
    /// Follows `sources` from now on, each change counted in `room`. What they hold at the start moves nothing.
    pub fn start(room: Arc<Room>, sources: Sources) -> io::Result<Moves> {
        let (inputs, heard) = mpsc::channel();
        let mut follower = Follower::of(room, sources, Kernel::start(inputs.clone())?);
        let thread =
            thread::Builder::new()
                .name("co moves".to_owned())
                .spawn(move || {
                    let hearing = Hearing(Arc::clone(&follower.room));
                    follower.run(&heard);
                    drop(hearing);
                })?;
        Ok(Moves {
            inputs,
            thread: Some(thread),
        })
    }
}

impl Drop for Moves {
    fn drop(&mut self) {
        if self.inputs.send(STOP).is_err() {
            tracing::debug!("co_watch::moves: the thread had ended");
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("co_watch::moves: the thread panicked");
        }
    }
}

/// Held while the changes are counted: dropped, by a panic too, it tells the room that they are no more.
struct Hearing(Arc<Room>);

impl Drop for Hearing {
    fn drop(&mut self) {
        self.0.deafen();
    }
}

/// One file whose every change moves a part.
struct Watched {
    part: Part,
    path: PathBuf,
    stands: Option<FileStamp>,
}

impl Watched {
    /// Whether `changed` is the file, or its folder, where a file written anew appears.
    fn is_at(&self, changed: &Path) -> bool {
        self.path == changed || self.path.parent() == Some(changed)
    }
}

/// What a live session's record says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Session {
    /// When its process started, which tells it from a later one of the same pid.
    started: Option<String>,
    /// The session it runs for.
    runs: Option<String>,
    /// `busy` while it runs a turn.
    status: Option<String>,
}

impl Session {
    /// The session `record` names, while its process runs.
    fn of(record: &SessionRecord) -> Option<Session> {
        record.alive().then(|| Session {
            started: record.proc_start.clone(),
            runs: record.session().map(str::to_owned),
            status: record.status.clone(),
        })
    }
}

struct Follower {
    room: Arc<Room>,
    kernel: Kernel,
    files: Vec<Watched>,
    records: SessionRecords,
    /// The live sessions, by their processes.
    sessions: BTreeMap<i32, Session>,
}

impl Follower {
    fn of(room: Arc<Room>, sources: Sources, kernel: Kernel) -> Follower {
        let Sources {
            journal,
            list,
            quiet,
            sessions: records,
        } = sources;
        let files = [
            (Part::Store, journal),
            (Part::Unnamed, Some(list)),
            (Part::Quiet, quiet),
        ];
        let files = files.into_iter().filter_map(|(part, path)| {
            Some(Watched {
                part,
                path: path?,
                stands: None,
            })
        });
        let mut follower = Follower {
            room,
            kernel,
            files: files.collect(),
            records,
            sessions: BTreeMap::new(),
        };
        let folders: Vec<PathBuf> = follower
            .files
            .iter()
            .filter_map(|file| file.path.parent())
            .chain([follower.records.0.as_path()])
            .map(Path::to_owned)
            .collect();
        for folder in folders {
            if let Err(error) = follower.kernel.follow(&folder) {
                tracing::warn!(%error, "co_watch::moves: a file written anew there is not heard");
            }
        }
        for n in 0..follower.files.len() {
            follower.look_at_file(n);
        }
        follower.look_at_sessions();
        follower
    }

    /// Counts each change heard until [`STOP`]. A burst heard by now counts once for each part.
    fn run(&mut self, heard: &Receiver<Input>) {
        while let Ok(first) = heard.recv() {
            let mut moved = Vec::new();
            for input in [first].into_iter().chain(heard.try_iter()) {
                match input {
                    STOP => return,
                    Input::Changed(path) | Input::Dropped(path) => {
                        moved.extend(self.changed(&path))
                    }
                    Input::Exited(pid) => moved.extend(self.exited(pid)),
                    Input::Stopped(source) => {
                        tracing::error!(
                            source,
                            "co_watch::moves: no change of a file or a session is heard any more"
                        );
                        return;
                    }
                    Input::News | Input::Due => {}
                }
            }
            moved.sort_unstable();
            moved.dedup();
            for part in moved {
                self.room.moved(part);
            }
        }
    }

    /// The parts a change at `path` moved.
    fn changed(&mut self, path: &Path) -> Vec<Part> {
        let at: Vec<usize> = (0..self.files.len())
            .filter(|&n| self.files[n].is_at(path))
            .collect();
        let mut moved: Vec<Part> = at
            .into_iter()
            .filter_map(|n| self.look_at_file(n))
            .collect();
        let sessions = if path == self.records.0 {
            self.look_at_sessions()
        } else if path.parent() == Some(self.records.0.as_path()) {
            let pid = path.file_stem().and_then(|pid| pid.to_str()?.parse().ok());
            pid.is_some_and(|pid| self.look_at_session(pid))
        } else {
            false
        };
        moved.extend(sessions.then_some(Part::Staff));
        moved
    }

    /// Follows the `n`th file where it stands now, and says its part when it is not as it was at the last look. It is
    /// followed before it is looked at, so no write falls between the two.
    fn look_at_file(&mut self, n: usize) -> Option<Part> {
        let file = &mut self.files[n];
        // A file not there yet appears in its folder, which is followed.
        let stands = match self.kernel.follow(&file.path) {
            Ok(()) => FileStamp::of(&file.path).ok().flatten(),
            Err(error) => {
                tracing::debug!(%error, "co_watch::moves: the file is not there now");
                None
            }
        };
        let moved = file.stands != stands;
        file.stands = stands;
        moved.then_some(file.part)
    }

    /// Looks at each record in the folder, one not written yet too, and those known alone while it does not list;
    /// whether a live session is not as it was.
    fn look_at_sessions(&mut self) -> bool {
        let mut pids = self.records.pids().unwrap_or_else(|error| {
            tracing::warn!(%error, "co_watch::moves: a new session is not seen");
            Vec::new()
        });
        pids.extend(self.sessions.keys());
        pids.into_iter()
            .fold(false, |moved, pid| self.look_at_session(pid) | moved)
    }

    /// Follows the record of `pid` and its process's exit; whether its session is not as it was at the last look.
    fn look_at_session(&mut self, pid: i32) -> bool {
        let file = self.records.0.join(format!("{pid}.json"));
        if let Err(error) = self.kernel.follow(&file) {
            tracing::debug!(%error, "co_watch::moves: the session's record is not there now");
        }
        let record = self.records.record(Pid(pid));
        // Claude Code empties a record before it writes it anew. That write is heard too, and so is the process's end.
        if record.is_none() && file.exists() {
            return false;
        }
        let mut stands = record.as_ref().and_then(Session::of);
        let known = self.sessions.get(&pid);
        if let Some(session) = &stands
            && known.is_none_or(|known| known.started != session.started)
        {
            match u32::try_from(pid).map(|pid| self.kernel.await_exit(pid)) {
                Ok(Ok(())) => {}
                refused => tracing::warn!(
                    pid,
                    ?refused,
                    "co_watch::moves: the session's end is not heard"
                ),
            }
            // A process that ended before its exit was awaited left its pid to another.
            stands = self.session(pid);
        }
        let moved = self.sessions.get(&pid) != stands.as_ref();
        match stands {
            Some(session) => self.sessions.insert(pid, session),
            None => self.sessions.remove(&pid),
        };
        moved
    }

    fn session(&self, pid: i32) -> Option<Session> {
        self.records.record(Pid(pid)).as_ref().and_then(Session::of)
    }

    /// Takes the ended process `pid` off the live sessions, and says the part it moved. A later process of the same pid
    /// is looked at in its place.
    fn exited(&mut self, pid: u32) -> Option<Part> {
        let pid = i32::try_from(pid).ok()?;
        let ended = self.sessions.remove(&pid)?;
        if self
            .session(pid)
            .is_some_and(|session| session.started != ended.started)
        {
            self.look_at_session(pid);
        }
        Some(Part::Staff)
    }
}
