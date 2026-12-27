//! The listener on macOS: one kqueue holds the wake pipe, each followed file or folder (EVFILT_VNODE), each awaited
//! process (EVFILT_PROC) and the alarm, a kqueue of its own that holds one timer.

use std::{
    collections::BTreeMap,
    fs::File,
    io,
    os::fd::{
        AsFd as _,
        AsRawFd,
        RawFd,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc::Sender,
};

use jiff::Timestamp;
use kqueue::{
    EventData,
    EventFilter,
    FilterFlag,
    Ident,
    Proc,
    Vnode,
    Watcher,
};
use nix::{
    errno::Errno,
    sys::event::{
        self,
        EvFlags,
        KEvent,
        Kqueue,
    },
};

use super::{
    Asked,
    Follow,
    FollowError,
    Requests,
};
use crate::{
    plain::{
        FileId,
        Plain,
    },
    watcher::Input,
};

/// What a file or folder change the loop hears of: a write, growth, a cut, a rename, a removal or a revoke.
const CHANGES: FilterFlag = FilterFlag::NOTE_WRITE
    .union(FilterFlag::NOTE_EXTEND)
    .union(FilterFlag::NOTE_DELETE)
    .union(FilterFlag::NOTE_RENAME)
    .union(FilterFlag::NOTE_REVOKE);

/// The thread that blocks in kqueue and posts what it hears.
pub(crate) struct Listener {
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
    alarm: Alarm,
    inputs: Sender<Input>,
}

/// One time of the wall clock, on a kqueue of its own: readable once the time has come.
struct Alarm(Kqueue);

/// The alarm's one timer.
const TIMER: usize = 0;

impl Alarm {
    /// Set to `at`, or to no time. By `NOTE_MACH_CONTINUOUS_TIME` it runs on while the machine sleeps.
    fn set(&self, at: Option<Timestamp>) -> io::Result<()> {
        let timer = |flags, notes, at| {
            KEvent::new(TIMER, event::EventFilter::EVFILT_TIMER, flags, notes, at, 0)
        };
        let none = event::FilterFlag::empty();
        // The timer before goes first: one that has fired and was not read yet would be heard as the new one.
        match self
            .0
            .kevent(&[timer(EvFlags::EV_DELETE, none, 0)], &mut [], None)
        {
            Ok(_) | Err(Errno::ENOENT) => {}
            Err(error) => return Err(error.into()),
        }
        let Some(at) = at else { return Ok(()) };
        // Rounded up, so that the time has come when it is heard.
        let at = isize::try_from(at.as_millisecond().div_euclid(1000) + 1)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let wall = event::FilterFlag::from_bits_retain(
            libc::NOTE_SECONDS | libc::NOTE_ABSOLUTE | libc::NOTE_MACH_CONTINUOUS_TIME,
        );
        let flags = EvFlags::EV_ADD | EvFlags::EV_ONESHOT;
        self.0.kevent(&[timer(flags, wall, at)], &mut [], None)?;
        Ok(())
    }

    /// Whether the time has come; heard once.
    fn rang(&self) -> io::Result<bool> {
        let empty = KEvent::new(
            TIMER,
            event::EventFilter::EVFILT_TIMER,
            EvFlags::empty(),
            event::FilterFlag::empty(),
            0,
            0,
        );
        let at_once = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        Ok(self.0.kevent(&[], &mut [empty], Some(at_once))? > 0)
    }
}

impl Listener {
    /// A kqueue that wakes on the request pipe.
    pub(crate) fn new(requests: Requests, inputs: Sender<Input>) -> io::Result<Listener> {
        let mut watcher = Watcher::new()?;
        watcher.add_fd(
            requests.woken.as_raw_fd(),
            EventFilter::EVFILT_READ,
            FilterFlag::empty(),
        )?;
        let alarm = Alarm(Kqueue::new()?);
        watcher.add_fd(
            alarm.0.as_fd().as_raw_fd(),
            EventFilter::EVFILT_READ,
            FilterFlag::empty(),
        )?;
        watcher.watch()?;
        Ok(Listener {
            requests,
            queue: Queue {
                watcher,
                followed: BTreeMap::new(),
                alarm,
                inputs,
            },
        })
    }

    /// Blocks in kqueue and posts each change and exit, until asked to stop or the loop is gone; an error from kqueue
    /// or the request pipe ends it. A wait a signal cut short is waited again.
    pub(crate) fn run(mut self) -> io::Result<()> {
        loop {
            let event = self.queue.watcher.poll_forever(None).ok_or_else(|| {
                io::Error::other("kqueue returned no event to a wait with no deadline")
            })?;
            let heard = match (event.ident, event.data) {
                (Ident::Fd(fd), EventData::ReadReady(_))
                    if fd == self.queue.alarm.0.as_fd().as_raw_fd() =>
                {
                    let rang = self.queue.alarm.rang()?;
                    rang.then_some(Input::Due).into_iter().collect()
                }
                (Ident::Fd(_), EventData::ReadReady(bytes)) => {
                    match self.requests.answer(bytes, &mut self.queue)? {
                        Asked::More => continue,
                        Asked::Stop => return Ok(()),
                    }
                }
                (Ident::Fd(fd), EventData::Vnode(change)) => {
                    self.queue.changed(fd, &change)
                }
                (Ident::Pid(pid), EventData::Proc(Proc::Exit(_))) => {
                    vec![self.queue.exited(pid)]
                }
                (_, EventData::Error(error))
                    if error.kind() == io::ErrorKind::Interrupted =>
                {
                    continue
                }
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
        match self
            .followed
            .iter()
            .find(|(_, followed)| followed.path == path)
        {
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
        let id = libc::pid_t::try_from(pid)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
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
                if let Err(removed) =
                    self.watcher.remove_pid(id, EventFilter::EVFILT_PROC)
                {
                    tracing::debug!(error = %removed, pid, "a refused process's watch was not on the record");
                }
                Err(error)
            }
        }
    }

    fn wake_at(&mut self, at: Option<Timestamp>) -> io::Result<()> {
        self.alarm.set(at)
    }
}

impl Queue {
    /// The change to the path followed through `fd`. A file removed, renamed or revoked no longer has its path, so its
    /// descriptor closes and the path is followed again: a file renamed over it is followed from now on, a path left
    /// empty waits for its folder's change, and a path that is now a link or does not open is dropped.
    fn changed(&mut self, fd: RawFd, change: &Vnode) -> Vec<Input> {
        let Some(path) = self.followed.get(&fd).map(|followed| followed.path.clone())
        else {
            return Vec::new();
        };
        let mut heard = vec![Input::Changed(path.clone())];
        if !matches!(change, Vnode::Delete | Vnode::Rename | Vnode::Revoke) {
            return heard;
        }
        self.unfollow(fd);
        match self.follow(&path) {
            Ok(()) => {}
            Err(FollowError::Open { source, .. })
                if source.kind() == io::ErrorKind::NotFound => {}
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
