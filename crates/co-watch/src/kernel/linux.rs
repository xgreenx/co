//! The listener on Linux: `poll` waits on the wake pipe, one inotify descriptor for the followed files and folders,
//! a pidfd for each awaited process, and a timerfd for the time asked for.

use std::{
    collections::BTreeMap,
    io,
    mem::MaybeUninit,
    os::fd::OwnedFd,
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc::Sender,
};

use jiff::Timestamp;
use rustix::{
    event::{
        PollFd,
        PollFlags,
        poll,
    },
    fs::inotify::{
        self,
        CreateFlags,
        ReadFlags,
        WatchFlags,
    },
    io::{
        Errno,
        ioctl_fionread,
        read,
    },
    process::{
        Pid,
        PidfdFlags,
        pidfd_open,
    },
    time::{
        Itimerspec,
        TimerfdClockId,
        TimerfdFlags,
        TimerfdTimerFlags,
        Timespec,
        timerfd_create,
        timerfd_settime,
    },
};

use super::{
    Asked,
    Follow,
    FollowError,
    Requests,
};
use crate::{
    plain::Plain,
    watcher::Input,
};

/// What a file or folder change the loop hears of, as kqueue's on macOS: a write or a cut, an entry added, removed or
/// renamed in a folder, and the path itself removed or renamed. A file removed while a process holds it open says so
/// only through its link count (ATTRIB) until the last holder closes it.
const CHANGES: WatchFlags = WatchFlags::MODIFY
    .union(WatchFlags::ATTRIB)
    .union(WatchFlags::CREATE)
    .union(WatchFlags::DELETE)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE_SELF)
    .union(WatchFlags::MOVE_SELF);

/// The inotify read buffer: room for many events at once, each a 16-byte header and its entry's name.
const EVENTS_READ: usize = 4096;

/// The thread that blocks in `poll` and posts what it hears.
pub(crate) struct Listener {
    requests: Requests,
    notify: Notify,
}

/// What `poll` woke for.
enum Woke {
    Request,
    Change,
    Exit(u32),
    Alarm,
}

/// The inotify descriptor and the pidfds, and the loop's channel that what they hear goes to.
struct Notify {
    inotify: OwnedFd,
    /// Each followed path, by its inotify watch.
    paths: BTreeMap<i32, PathBuf>,
    /// Each awaited process's pidfd, by its pid.
    exits: BTreeMap<u32, OwnedFd>,
    /// Readable once the time asked for has come, by the wall clock.
    alarm: OwnedFd,
    inputs: Sender<Input>,
}

impl Listener {
    /// An inotify descriptor, and no process awaited yet.
    pub(crate) fn new(requests: Requests, inputs: Sender<Input>) -> io::Result<Listener> {
        let inotify = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        Ok(Listener {
            requests,
            notify: Notify {
                inotify,
                paths: BTreeMap::new(),
                exits: BTreeMap::new(),
                alarm: timerfd_create(
                    TimerfdClockId::Realtime,
                    TimerfdFlags::CLOEXEC | TimerfdFlags::NONBLOCK,
                )?,
                inputs,
            },
        })
    }

    /// Blocks in `poll` and posts each change and exit, until asked to stop or the loop is gone; an error from `poll`,
    /// inotify or the request pipe ends it.
    pub(crate) fn run(mut self) -> io::Result<()> {
        loop {
            if let Asked::Stop = self.wait()? {
                return Ok(());
            }
        }
    }

    /// One `poll`, and what it woke for answered or posted.
    fn wait(&mut self) -> io::Result<Asked> {
        let mut woke = vec![Woke::Request, Woke::Change, Woke::Alarm];
        let mut fds = vec![
            PollFd::new(&self.requests.woken, PollFlags::IN),
            PollFd::new(&self.notify.inotify, PollFlags::IN),
            PollFd::new(&self.notify.alarm, PollFlags::IN),
        ];
        for (pid, fd) in &self.notify.exits {
            woke.push(Woke::Exit(*pid));
            fds.push(PollFd::new(fd, PollFlags::IN));
        }
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(Errno::INTR) => return Ok(Asked::More),
            Err(error) => return Err(error.into()),
        }
        let ready: Vec<Woke> = woke
            .into_iter()
            .zip(&fds)
            .filter_map(|(woke, fd)| (!fd.revents().is_empty()).then_some(woke))
            .collect();
        for woke in ready {
            let heard = match woke {
                Woke::Request => {
                    let bytes = usize::try_from(ioctl_fionread(&self.requests.woken)?)
                        .map_err(|error| {
                            io::Error::new(io::ErrorKind::InvalidData, error)
                        })?;
                    match self.requests.answer(bytes, &mut self.notify)? {
                        Asked::More => continue,
                        Asked::Stop => return Ok(Asked::Stop),
                    }
                }
                Woke::Change => self.notify.changed()?,
                Woke::Exit(pid) => vec![self.notify.exited(pid)],
                Woke::Alarm => self.notify.rang()?,
            };
            for input in heard {
                if self.notify.inputs.send(input).is_err() {
                    return Ok(Asked::Stop);
                }
            }
        }
        Ok(Asked::More)
    }
}

impl Follow for Notify {
    fn follow(&mut self, path: &Path) -> Result<(), FollowError> {
        self.watch(path).map(|_| ())
    }

    /// `pidfd_open` refuses a process that is gone with ESRCH; its exit is then posted at once.
    fn await_exit(&mut self, pid: u32) -> io::Result<()> {
        let id = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{pid} is no process id"),
                )
            })?;
        match pidfd_open(id, PidfdFlags::empty()) {
            Ok(fd) => {
                self.exits.insert(pid, fd);
                Ok(())
            }
            Err(Errno::SRCH) => self
                .inputs
                .send(Input::Exited(pid))
                .map_err(|_| io::Error::other("the watcher's loop stopped")),
            Err(error) => Err(error.into()),
        }
    }

    fn wake_at(&mut self, at: Option<Timestamp>) -> io::Result<()> {
        let never = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // Rounded up, so that the time has come when it is heard.
        let at = at.map_or(never, |at| Timespec {
            tv_sec: at.as_millisecond().div_euclid(1000) + 1,
            tv_nsec: 0,
        });
        let once = Itimerspec {
            it_interval: never,
            it_value: at,
        };
        timerfd_settime(&self.alarm, TimerfdTimerFlags::ABSTIME, &once)?;
        Ok(())
    }
}

impl Notify {
    /// The time asked for, once it has come; a time set anew since the wake has not.
    fn rang(&self) -> io::Result<Vec<Input>> {
        let mut times = [0; size_of::<u64>()];
        match read(&self.alarm, &mut times) {
            Ok(_) => Ok(vec![Input::Due]),
            Err(Errno::AGAIN | Errno::INTR) => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// The followed paths that changed, from every inotify event waiting. A file moved away, removed, or whose link
    /// count changed may no longer have its path, so the path is followed again, as kqueue's is: a file renamed over it
    /// is followed from now on, a path left empty waits for its folder's change, and a path that is now a link or does
    /// not open is dropped. Lost events count as a change to every path, each followed again, since one of them may
    /// have been that move.
    fn changed(&mut self) -> io::Result<Vec<Input>> {
        let mut heard = Vec::new();
        for (watch, flags) in self.events()? {
            if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
                let followed: Vec<(i32, PathBuf)> = self
                    .paths
                    .iter()
                    .map(|(w, path)| (*w, path.clone()))
                    .collect();
                for (followed, path) in followed {
                    heard.push(Input::Changed(path.clone()));
                    heard.extend(self.follow_again(followed, path));
                }
                continue;
            }
            if flags.contains(ReadFlags::IGNORED) {
                self.paths.remove(&watch);
                continue;
            }
            let Some(path) = self.paths.get(&watch).cloned() else {
                continue;
            };
            heard.push(Input::Changed(path.clone()));
            if flags.intersects(
                ReadFlags::MOVE_SELF | ReadFlags::DELETE_SELF | ReadFlags::ATTRIB,
            ) {
                heard.extend(self.follow_again(watch, path));
            }
        }
        Ok(heard)
    }

    /// Every inotify event waiting, by watch. A write to an entry of a followed folder, or a change of its attributes,
    /// is none of the folder's, as kqueue has it.
    fn events(&self) -> io::Result<Vec<(i32, ReadFlags)>> {
        let mut buffer = [MaybeUninit::uninit(); EVENTS_READ];
        let mut events = inotify::Reader::new(&self.inotify, &mut buffer);
        let mut read = Vec::new();
        loop {
            match events.next() {
                Ok(event) => {
                    let of_an_entry = event.file_name().is_some();
                    if !(of_an_entry
                        && event
                            .events()
                            .intersects(ReadFlags::MODIFY | ReadFlags::ATTRIB))
                    {
                        read.push((event.wd(), event.events()));
                    }
                }
                Err(Errno::AGAIN) => return Ok(read),
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Follows `path` again after its file `watch` was moved, removed or relinked: the old watch goes once the path
    /// names another file or none, and a path that is now a link or does not open is dropped.
    fn follow_again(&mut self, watch: i32, path: PathBuf) -> Option<Input> {
        let again = self.watch(&path);
        if !matches!(again, Ok(same) if same == watch) {
            self.paths.remove(&watch);
            if let Err(error) = inotify::remove_watch(&self.inotify, watch) {
                tracing::debug!(%error, path = %path.display(), "a replaced file's watch was already gone");
            }
        }
        match again {
            Ok(_) => None,
            Err(FollowError::Open { source, .. })
                if source.kind() == io::ErrorKind::NotFound =>
            {
                None
            }
            Err(error) => {
                tracing::warn!(%error, "a replaced file the watcher followed is dropped");
                Some(Input::Dropped(path))
            }
        }
    }

    /// Adds the watch on `path` without following a link (IN_DONT_FOLLOW); the path's own entry must then be a regular
    /// file or a folder, or the watch goes at once.
    fn watch(&mut self, path: &Path) -> Result<i32, FollowError> {
        let watch =
            inotify::add_watch(&self.inotify, path, CHANGES | WatchFlags::DONT_FOLLOW)
                .map_err(|error| FollowError::Open {
                    path: path.to_owned(),
                    source: error.into(),
                })?;
        if let Err(refused) = Plain::check(path) {
            if let Err(error) = inotify::remove_watch(&self.inotify, watch) {
                tracing::debug!(%error, path = %path.display(), "a refused path's watch was already gone");
            }
            return Err(FollowError::of(path, refused));
        }
        self.paths.insert(watch, path.to_owned());
        Ok(watch)
    }

    /// The exited process's pidfd closes.
    fn exited(&mut self, pid: u32) -> Input {
        self.exits.remove(&pid);
        Input::Exited(pid)
    }
}
