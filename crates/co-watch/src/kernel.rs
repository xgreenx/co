//! The kernel's word on the files, folders and processes the watcher follows: a write, a new folder entry or a
//! process's exit reaches the loop as it happens, with no poll, and so does a time of the wall clock. kqueue tells it on
//! macOS; inotify, a pidfd per process and a timerfd on Linux.

use std::{
    io::{
        self,
        PipeReader,
        PipeWriter,
        Read,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc::{
        self,
        Receiver,
        Sender,
    },
    thread::{
        self,
        JoinHandle,
    },
};

use jiff::Timestamp;

use crate::{
    plain::Refused,
    watcher::{
        Input,
        StopNotice,
    },
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
use linux::Listener;
#[cfg(target_os = "macos")]
use macos::Listener;

/// Why a path is not followed.
#[derive(Debug, thiserror::Error)]
pub enum FollowError {
    /// The path did not open: it does not exist, is not readable, or no descriptor was left.
    #[error("{path} is not followed: {source}")]
    Open {
        /// The path asked for.
        path: PathBuf,
        /// What opening it failed with.
        #[source]
        source: io::Error,
    },
    /// The path is a link, a socket, a pipe or a device, which is never followed: a link planted in a followed folder
    /// could point at a key file.
    #[error("{path} is not followed: it is neither a regular file nor a folder")]
    Kind {
        /// The path asked for.
        path: PathBuf,
    },
    /// The listener thread is gone.
    #[error("the watcher's kernel listener stopped")]
    Stopped,
}

impl FollowError {
    /// The error for `path` that `refused` says.
    fn of(path: &Path, refused: Refused) -> FollowError {
        match refused {
            Refused::Open(source) => FollowError::Open {
                path: path.to_owned(),
                source,
            },
            Refused::Kind => FollowError::Kind {
                path: path.to_owned(),
            },
        }
    }
}

/// What the loop asks the listener to do, with where its answer goes.
#[derive(Debug)]
enum Request {
    Follow(PathBuf, Sender<Result<(), FollowError>>),
    AwaitExit(u32, Sender<io::Result<()>>),
    WakeAt(Option<Timestamp>, Sender<io::Result<()>>),
    Stop,
}

/// The listener thread's handle: requests reach it through a channel, and a byte on its pipe wakes it.
#[derive(Debug)]
pub struct Kernel {
    requests: Sender<Request>,
    wake: PipeWriter,
    listener: Option<JoinHandle<()>>,
}

impl Kernel {
    /// A listener posting what it hears to `inputs`, on a thread of its own. A listener that ends on an error or a
    /// panic posts `Input::Stopped("kernel")`.
    pub fn start(inputs: Sender<Input>) -> io::Result<Kernel> {
        let (woken, wake) = io::pipe()?;
        let (requests, asked) = mpsc::channel();
        let notice = inputs.clone();
        let listener = Listener::new(Requests { woken, asked }, inputs)?;
        let notice = StopNotice::new("kernel", notice);
        let listener = thread::Builder::new()
            .name("co-watch-kernel".into())
            .spawn(move || match listener.run() {
                Ok(()) => notice.withdraw(),
                Err(error) => {
                    tracing::warn!(%error, "the watcher's kernel listener stopped: no change or exit is heard")
                }
            })?;
        Ok(Kernel {
            requests,
            wake,
            listener: Some(listener),
        })
    }

    /// Hears of each change to the file or folder at `path` from now on; a folder changes when an entry is added,
    /// removed or renamed in it. A file replaced by a rename over it is followed again at its path. Refused for a path
    /// that does not open, and for one that is not a regular file or a folder.
    ///
    /// A caller follows a path before it reads it, so no write between the read and the watch goes unheard.
    pub fn follow(&self, path: &Path) -> Result<(), FollowError> {
        let (answer, answered) = mpsc::channel();
        self.ask(Request::Follow(path.to_owned(), answer))
            .map_err(|_| FollowError::Stopped)?;
        answered.recv().map_err(|_| FollowError::Stopped)?
    }

    /// Hears of the exit of the process `pid`; a process already gone is heard of at once.
    pub fn await_exit(&self, pid: u32) -> io::Result<()> {
        let (answer, answered) = mpsc::channel();
        self.ask(Request::AwaitExit(pid, answer))?;
        answered.recv().map_err(|_| Self::stopped())?
    }

    /// Hears [`Input::Due`] once the wall clock says `at`, in place of the time asked for before; none asks for no time.
    /// The clock runs on while the machine sleeps, so a time that passed meanwhile is heard as it wakes.
    pub fn wake_at(&self, at: Option<Timestamp>) -> io::Result<()> {
        let (answer, answered) = mpsc::channel();
        self.ask(Request::WakeAt(at, answer))?;
        answered.recv().map_err(|_| Self::stopped())?
    }

    fn ask(&self, request: Request) -> io::Result<()> {
        self.requests.send(request).map_err(|_| Self::stopped())?;
        (&self.wake).write_all(&[1])
    }

    fn stopped() -> io::Error {
        io::Error::other("the watcher's kernel listener stopped")
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        if let Err(error) = self.ask(Request::Stop) {
            tracing::warn!(%error, "the watcher's kernel listener did not hear its stop");
            return;
        }
        if let Some(listener) = self.listener.take()
            && listener.join().is_err()
        {
            tracing::warn!("the watcher's kernel listener panicked");
        }
    }
}

/// What each platform's listener does for the loop's requests.
trait Follow {
    /// Hears of each change to the file or folder at `path` from now on.
    fn follow(&mut self, path: &Path) -> Result<(), FollowError>;

    /// Hears of the exit of the process `pid`, and posts it at once for a process already gone.
    fn await_exit(&mut self, pid: u32) -> io::Result<()>;

    /// Hears once the wall clock says `at`, in place of the time before; none hears of no time.
    fn wake_at(&mut self, at: Option<Timestamp>) -> io::Result<()>;
}

/// The loop's requests, and the pipe whose bytes wake the listener for them.
struct Requests {
    woken: PipeReader,
    asked: Receiver<Request>,
}

impl Requests {
    /// Drains `bytes` wake bytes and answers every request waiting through `kernel`.
    fn answer(&mut self, bytes: usize, kernel: &mut impl Follow) -> io::Result<Asked> {
        let mut drained = vec![0; bytes];
        self.woken.read_exact(&mut drained)?;
        while let Ok(request) = self.asked.try_recv() {
            let answered = match request {
                Request::Follow(path, answer) => {
                    answer.send(kernel.follow(&path)).is_ok()
                }
                Request::AwaitExit(pid, answer) => {
                    answer.send(kernel.await_exit(pid)).is_ok()
                }
                Request::WakeAt(at, answer) => answer.send(kernel.wake_at(at)).is_ok(),
                Request::Stop => return Ok(Asked::Stop),
            };
            if !answered {
                tracing::debug!("a kernel request's caller stopped waiting");
            }
        }
        Ok(Asked::More)
    }
}

/// Whether the listener keeps listening after the requests it answered.
enum Asked {
    More,
    Stop,
}
