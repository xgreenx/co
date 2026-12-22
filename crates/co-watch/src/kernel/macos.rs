//! The listener on macOS: one kqueue holds the wake pipe, each followed file or folder (EVFILT_VNODE) and each
//! awaited process (EVFILT_PROC).

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use kqueue::{EventData, EventFilter, FilterFlag, Ident, Proc, Vnode, Watcher};

use super::{Asked, Follow, FollowError, Requests};
use crate::plain::{FileId, Plain};
use crate::watcher::Input;

/// What a file or folder change the loop hears of: a write, growth, a cut, a rename, a removal or a revoke.
const CHANGES: FilterFlag = FilterFlag::NOTE_WRITE
    .union(FilterFlag::NOTE_EXTEND)
    .union(FilterFlag::NOTE_DELETE)
    .union(FilterFlag::NOTE_RENAME)
    .union(FilterFlag::NOTE_REVOKE);

/// The thread that blocks in kqueue and posts what it hears.
pub struct Listener {
    requests: Requests,
    queue: Queue,
}

/// A followed path and the descriptor kqueue watches it through, opened for events only (O_EVTONLY), so it keeps no
/// volume busy.
struct Followed {
    path: PathBuf,
    file: File,
    id: FileId,
}

/// The kqueue, the followed files by descriptor, and the loop's channel that what it hears goes to.
struct Queue {
    watcher: Watcher,
    followed: BTreeMap<RawFd, Followed>,
    inputs: Sender<Input>,
}

impl Listener {
    /// A kqueue that wakes on the request pipe.
    pub fn new(requests: Requests, inputs: Sender<Input>) -> io::Result<Listener> {
        let mut watcher = Watcher::new()?;
        watcher.add_fd(
            requests.woken.as_raw_fd(),
            EventFilter::EVFILT_READ,
            FilterFlag::empty(),
        )?;
        watcher.watch()?;
        Ok(Listener {
            requests,
            queue: Queue {
                watcher,
                followed: BTreeMap::new(),
                inputs,
            },
        })
    }

    /// Blocks in kqueue and posts each change and exit, until asked to stop or the loop is gone; an error from kqueue
    /// or the request pipe ends it. A wait a signal cut short is waited again.
    pub fn run(mut self) -> io::Result<()> {
        loop {
            let event = self
                .queue
                .watcher
                .poll_forever(None)
                .ok_or_else(|| io::Error::other("kqueue returned no event to a wait with no deadline"))?;
            let heard = match (event.ident, event.data) {
                (Ident::Fd(_), EventData::ReadReady(bytes)) => match self.requests.answer(bytes, &mut self.queue)? {
                    Asked::More => continue,
                    Asked::Stop => return Ok(()),
                },
                (Ident::Fd(fd), EventData::Vnode(change)) => self.queue.changed(fd, &change),
                (Ident::Pid(pid), EventData::Proc(Proc::Exit(_))) => vec![self.queue.exited(pid)],
                (_, EventData::Error(error)) if error.kind() == io::ErrorKind::Interrupted => continue,
                (_, EventData::Error(error)) => return Err(error),
                _ => continue,
            };
            for input in heard {
                if self.queue.inputs.send(input).is_err() {
                    return Ok(());
                }
            }
        }
    }
}

impl Follow for Queue {
    /// A path already followed on the same file stays one watch; one followed on another file is dropped first.
    fn follow(&mut self, path: &Path) -> Result<(), FollowError> {
        let file = Plain::open(path, libc::O_EVTONLY)
            .map_err(|refused| FollowError::of(path, refused))?
            .file();
        let fd = file.as_raw_fd();
        let refused = |source| FollowError::Open {
            path: path.to_owned(),
            source,
        };
        let id = FileId::from(&file.metadata().map_err(refused)?);
        match self.followed.iter().find(|(_, followed)| followed.path == path) {
            Some((_, followed)) if followed.id == id => return Ok(()),
            Some((&old, _)) => self.unfollow(old),
            None => {}
        }
        self.watcher
            .add_fd(fd, EventFilter::EVFILT_VNODE, CHANGES)
            .map_err(refused)?;
        if let Err(source) = self.watcher.watch() {
            // `watch()` sends the crate's whole record again each time, so a refused entry left there fails every
            // later follow and await.
            if let Err(error) = self.watcher.remove_fd(fd, EventFilter::EVFILT_VNODE) {
                tracing::debug!(%error, path = %path.display(), "a refused file's watch was not on the record");
            }
            return Err(refused(source));
        }
        self.followed.insert(
            fd,
            Followed {
                path: path.to_owned(),
                file,
                id,
            },
        );
        Ok(())
    }

    /// kqueue refuses a process that is gone with ESRCH; its exit is then posted at once. Any other refusal leaves the
    /// process unwatched.
    fn await_exit(&mut self, pid: u32) -> io::Result<()> {
        let id = libc::pid_t::try_from(pid).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        self.watcher
            .add_pid(id, EventFilter::EVFILT_PROC, FilterFlag::NOTE_EXIT)?;
        match self.watcher.watch() {
            Ok(()) => Ok(()),
            Err(error) if error.raw_os_error() == Some(libc::ESRCH) => {
                let heard = self.exited(id);
                self.inputs
                    .send(heard)
                    .map_err(|_| io::Error::other("the watcher's loop stopped"))
            }
            Err(error) => {
                if let Err(removed) = self.watcher.remove_pid(id, EventFilter::EVFILT_PROC) {
                    tracing::debug!(error = %removed, pid, "a refused process's watch was not on the record");
                }
                Err(error)
            }
        }
    }
}

impl Queue {
    /// The change to the path followed through `fd`. A file removed, renamed or revoked no longer has its path, so its
    /// descriptor closes and the path is followed again: a file renamed over it is followed from now on, a path left
    /// empty waits for its folder's change, and a path that is now a link or does not open is dropped.
    fn changed(&mut self, fd: RawFd, change: &Vnode) -> Vec<Input> {
        let Some(path) = self.followed.get(&fd).map(|followed| followed.path.clone()) else {
            return Vec::new();
        };
        let mut heard = vec![Input::Changed(path.clone())];
        if !matches!(change, Vnode::Delete | Vnode::Rename | Vnode::Revoke) {
            return heard;
        }
        self.unfollow(fd);
        match self.follow(&path) {
            Ok(()) => {}
            Err(FollowError::Open { source, .. }) if source.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "a replaced file the watcher followed is dropped");
                heard.push(Input::Dropped(path));
            }
        }
        heard
    }

    /// Stops following the file watched through `fd`: its watch leaves kqueue and the crate's record, and the
    /// descriptor closes.
    fn unfollow(&mut self, fd: RawFd) {
        if let Some(replaced) = self.followed.remove(&fd) {
            if let Err(error) = self
                .watcher
                .remove_fd(replaced.file.as_raw_fd(), EventFilter::EVFILT_VNODE)
            {
                tracing::debug!(%error, path = %replaced.path.display(), "a replaced file's watch was already gone");
            }
            drop(replaced);
        }
    }

    /// The kernel drops an exited process's watch itself, so only the queue's own record of it goes; the delete it
    /// sends then fails, which says nothing.
    fn exited(&mut self, pid: libc::pid_t) -> Input {
        if let Err(error) = self.watcher.remove_pid(pid, EventFilter::EVFILT_PROC) {
            tracing::debug!(%error, pid, "an exited process's watch was already gone");
        }
        Input::Exited(pid.unsigned_abs())
    }
}
