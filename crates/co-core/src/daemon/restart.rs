//! A restarting daemon binding its socket again: the kernel's word that the socket's folder changed, for as long as
//! the daemon's start takes. A call sleeps on it, never on a clock.

use std::{
    io,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

use crate::Deadline as _;

/// The changes to a daemon's socket folder from the moment it is watched: watch it before the ask that may find no
/// daemon, so a bind between that ask and the sleep is not missed.
pub struct Restart {
    folder: kernel::Folder,
    path: PathBuf,
    /// When the restart's time passes; none for a span past the clock's range, which waits without bound.
    until: Option<Instant>,
}

impl Restart {
    /// Watches `folder` from now, for `within` at most.
    pub fn of(folder: &Path, within: Duration) -> io::Result<Restart> {
        Ok(Restart {
            folder: kernel::Folder::of(folder)?,
            path: folder.to_owned(),
            until: Instant::now().checked_add(within),
        })
    }

    /// Sleeps until the folder changes, true, or until the restart's time passes or the watch fails, false. A change
    /// before the call ends it at once; a wake the kernel gives for nothing reads as a change, and the caller asks
    /// again and finds no daemon as before.
    pub fn wait(&mut self) -> bool {
        let left = match self.until {
            Some(until) => match until.left() {
                Some(left) => Some(left),
                None => return false,
            },
            None => None,
        };
        self.folder.wait(left).unwrap_or_else(|error| {
            tracing::warn!(folder = %self.path.display(), %error, "the co daemon's socket folder's watch failed");
            false
        })
    }
}

#[cfg(target_os = "macos")]
mod kernel {
    use std::{
        io,
        path::Path,
        time::Duration,
    };

    use kqueue::{
        EventData,
        EventFilter,
        FilterFlag,
        Watcher,
    };

    /// A kqueue on the folder, for a file added, renamed or removed in it.
    pub(crate) struct Folder(Watcher);

    impl Folder {
        pub(crate) fn of(folder: &Path) -> io::Result<Folder> {
            let mut watcher = Watcher::new()?;
            watcher.add_filename(
                folder,
                EventFilter::EVFILT_VNODE,
                FilterFlag::NOTE_WRITE,
            )?;
            watcher.watch()?;
            Ok(Folder(watcher))
        }

        pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<bool> {
            let Some(event) = self.0.poll_forever(timeout) else {
                return Ok(false);
            };
            if let EventData::Error(e) = event.data
                && e.kind() != io::ErrorKind::Interrupted
            {
                return Err(e);
            }
            // The rest of a burst, a stale socket's removal and the new one's rename among them, is the same change.
            while self.0.poll(None).is_some() {}
            Ok(true)
        }
    }
}

#[cfg(target_os = "linux")]
mod kernel {
    use std::{
        io,
        mem::MaybeUninit,
        os::fd::OwnedFd,
        path::Path,
        time::Duration,
    };

    use rustix::{
        event::{
            PollFd,
            PollFlags,
            Timespec,
            poll,
        },
        fs::inotify::{
            self,
            CreateFlags,
            WatchFlags,
        },
        io::Errno,
    };

    /// An inotify watch on the folder, for a file added, renamed or removed in it.
    pub(crate) struct Folder(OwnedFd);

    impl Folder {
        pub(crate) fn of(folder: &Path) -> io::Result<Folder> {
            let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
            let flags = WatchFlags::CREATE
                | WatchFlags::DELETE
                | WatchFlags::MOVED_FROM
                | WatchFlags::MOVED_TO;
            inotify::add_watch(&fd, folder, flags)?;
            Ok(Folder(fd))
        }

        pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<bool> {
            let timeout = timeout
                .map(|t| {
                    Timespec::try_from(t)
                        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
                })
                .transpose()?;
            let mut fds = [PollFd::new(&self.0, PollFlags::IN)];
            match poll(&mut fds, timeout.as_ref()) {
                Ok(0) => return Ok(false),
                Ok(_) | Err(Errno::INTR) => {}
                Err(e) => return Err(e.into()),
            }
            // The rest of a burst is the same change.
            let mut buffer = [MaybeUninit::uninit(); 4096];
            let mut events = inotify::Reader::new(&self.0, &mut buffer);
            loop {
                match events.next() {
                    Ok(_) => {}
                    Err(Errno::AGAIN | Errno::INTR) => return Ok(true),
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
}
