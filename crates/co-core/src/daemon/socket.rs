//! The client end of the co daemon's socket: one request line out and one reply line back, within the caller's
//! deadline.

use std::{
    io::{
        self,
        ErrorKind,
        Read,
        Write,
    },
    os::unix::net::UnixStream,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

use rustix::{
    event::{
        PollFd,
        PollFlags,
        Timespec,
        poll,
    },
    io::Errno,
};
use serde_json::value::RawValue;

use super::{
    Daemon,
    RESTART,
    Request,
    Restart,
    Stamped,
    StoreId,
    Unanswered,
};
use crate::{
    Deadline as _,
    Home,
    IfThere as _,
    Refuses,
};

/// The longest path a socket address holds without its closing NUL: `sun_path` is 104 bytes on macOS and 108 on
/// Linux.
#[cfg(target_os = "macos")]
pub const SOCKET_PATH_MAX: usize = 103;
/// The longest path a socket address holds without its closing NUL: `sun_path` is 104 bytes on macOS and 108 on
/// Linux.
#[cfg(not(target_os = "macos"))]
pub const SOCKET_PATH_MAX: usize = 107;

/// How much of a reply one read takes.
const CHUNK: usize = 64 * 1024;

/// The longest one `poll` waits before the call reads the time left again: macOS's `poll` takes its timeout in an
/// `int` of milliseconds, which holds some 24.8 days, and refuses a longer one.
const LONGEST_POLL: Duration = Duration::from_secs(24 * 60 * 60);

/// The co daemon a store's commands ask, at its socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Socket {
    path: PathBuf,
    /// How long a call waits for the daemon to bind the socket again.
    restart: Duration,
}

/// Which store a co daemon serves, which names the home its socket and its folders are
/// under: the daemon binds by it and
/// every client asks by it.
#[derive(Clone, Copy, Debug)]
pub enum StoreKind<'h> {
    /// The company's store: its daemon is under the home the user database records, so a command that sets `HOME`
    /// reaches no other daemon.
    Company,
    /// A copy of it (`co daemon --tasks`, a `CO_STORE` folder): its daemon is under the `HOME` of the command
    /// naming the copy, so a member with a home of its own reaches the daemon started with that home.
    Copy(&'h Home),
}

/// Why a store's daemon has no socket a command can ask.
#[derive(Debug, thiserror::Error)]
pub enum NoSocket {
    /// The user database names no home for this user.
    #[error("no home for the co daemon's socket: {0}")]
    NoHome(#[source] io::Error),
    /// The path is longer than a socket address holds.
    #[error("the co daemon's socket {} is {len} bytes long; a socket address holds {SOCKET_PATH_MAX}", path.display())]
    TooLong {
        /// The socket's path.
        path: PathBuf,
        /// Its length in bytes.
        len: usize,
    },
}

impl Refuses for NoSocket {}

impl StoreKind<'_> {
    /// The home the store's daemon is under.
    pub fn home(self) -> io::Result<Home> {
        match self {
            StoreKind::Company => Home::of_user(),
            StoreKind::Copy(home) => Ok(home.clone()),
        }
    }
}

impl Socket {
    /// The daemon of the store `id`, under the home its `kind` names. launchd starts the company's again whenever it
    /// ends; nothing starts a copy's again, so a call that finds none ends at once.
    pub fn of(id: &StoreId, kind: StoreKind<'_>) -> Result<Socket, NoSocket> {
        let path = kind.home().map_err(NoSocket::NoHome)?.daemon_socket(id);
        match kind {
            StoreKind::Company => Socket::at(path),
            StoreKind::Copy(_) => Ok(Socket::at(path)?.restarting_within(Duration::ZERO)),
        }
    }

    /// The daemon listening at `path`, whose restart a call waits [`RESTART`] for.
    pub fn at(path: PathBuf) -> Result<Socket, NoSocket> {
        let len = path.as_os_str().len();
        if len > SOCKET_PATH_MAX {
            return Err(NoSocket::TooLong { path, len });
        }
        Ok(Socket {
            path,
            restart: RESTART,
        })
    }

    /// This daemon, whose restart a call waits `within` for.
    pub fn restarting_within(self, within: Duration) -> Socket {
        Socket {
            restart: within,
            ..self
        }
    }

    /// Where the daemon listens.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Daemon for Socket {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        deadline: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        let request = Request {
            route: route.to_owned(),
            ask,
        };
        let mut line = serde_json::to_vec(&Stamped::of(request, deadline))?;
        line.push(b'\n');
        let mut call = Call::open(&self.path, deadline)?;
        call.send(&line)?;
        let reply = call.reply()?;
        Ok(serde_json::from_slice(&reply)?)
    }

    /// The socket's folder, watched for the daemon's bind. A folder no daemon ever made has none coming.
    fn restart(&self) -> Option<Restart> {
        let folder = self.path.parent()?;
        Restart::of(folder, self.restart).if_there().unwrap_or_else(|error| {
            tracing::warn!(folder = %folder.display(), %error, "the co daemon's socket folder cannot be watched");
            None
        })
    }
}

/// One connection to the daemon, within the caller's deadline. The socket does not block: each write and read first
/// waits in `poll` for the time left, so a daemon that takes the request or sends its reply a few bytes at a time
/// answers within the deadline or not at all. The socket's own timeouts would restart with every byte, and macOS
/// refuses to set them once the daemon has closed its end.
struct Call<'a> {
    path: &'a Path,
    stream: UnixStream,
    /// When the deadline passes; none for a deadline past the clock's range, which waits without bound.
    until: Option<Instant>,
    deadline: Duration,
    /// Whether the whole ask was written: from then on the daemon may have acted on it.
    sent: bool,
}

impl<'a> Call<'a> {
    /// Connects to the daemon at `path`. A daemon that is not listening refuses at once, and so, on macOS, does one
    /// whose backlog is full; on Linux that connect waits for room.
    fn open(path: &'a Path, deadline: Duration) -> Result<Call<'a>, Unanswered> {
        let until = Instant::now().checked_add(deadline);
        let stream = UnixStream::connect(path).map_err(|error| {
            if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) {
                tracing::warn!(path = %path.display(), %error, "the co daemon's socket refused the connect");
            }
            Unanswered::NotRunning
        })?;
        let call = Call {
            path,
            stream,
            until,
            deadline,
            sent: false,
        };
        call.stream
            .set_nonblocking(true)
            .map_err(|error| call.lost(&error))?;
        Ok(call)
    }

    /// Writes all of `line`, or as much as the daemon takes before a write fails. A daemon that refuses a request
    /// early may write its reply and close before reading the rest, and the write racing that close fails with a
    /// broken pipe, a reset or, on macOS, "not connected". After any failed write the reply is read as any other, and
    /// none is no daemon answering. Only a whole line counts as sent, since the daemon reads none it did not take to
    /// its newline.
    fn send(&mut self, mut line: &[u8]) -> Result<(), Unanswered> {
        while !line.is_empty() {
            self.wait(PollFlags::OUT)?;
            match self.stream.write(line) {
                Ok(0) => {
                    self.stopped(&ErrorKind::WriteZero.into());
                    return Ok(());
                }
                Ok(written) => line = &line[written..],
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::Interrupted
                    ) => {}
                Err(error) => {
                    self.stopped(&error);
                    return Ok(());
                }
            }
        }
        self.sent = true;
        Ok(())
    }

    /// The reply line, without its newline. A daemon that closes before a whole line left the ask unanswered, with an
    /// outcome only it knows once the ask was sent.
    fn reply(&mut self) -> Result<Vec<u8>, Unanswered> {
        let mut line = Vec::new();
        let mut chunk = vec![0; CHUNK];
        loop {
            self.wait(PollFlags::IN)?;
            let read = match self.stream.read(&mut chunk) {
                Ok(0) => return Err(self.gone()),
                Ok(read) => &chunk[..read],
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::Interrupted
                    ) =>
                {
                    continue
                }
                Err(error) => return Err(self.lost(&error)),
            };
            match read.iter().position(|byte| *byte == b'\n') {
                Some(end) => {
                    line.extend_from_slice(&read[..end]);
                    return Ok(line);
                }
                None => line.extend_from_slice(read),
            }
        }
    }

    /// Waits until the socket is ready for `ready`, or closed, for the time left at most, one day per `poll`.
    fn wait(&self, ready: PollFlags) -> Result<(), Unanswered> {
        loop {
            let left = match self.until {
                Some(until) => Some(until.left().ok_or_else(|| self.late())?),
                None => None,
            };
            let timeout =
                left.and_then(|left| Timespec::try_from(left.min(LONGEST_POLL)).ok());
            match poll(&mut [PollFd::new(&self.stream, ready)], timeout.as_ref()) {
                Ok(0) | Err(Errno::INTR) => {}
                Ok(_) => return Ok(()),
                Err(error) => return Err(self.lost(&error.into())),
            }
        }
    }

    /// The deadline passed: late once the whole ask was sent, since the daemon may have acted on it.
    fn late(&self) -> Unanswered {
        if self.sent {
            Unanswered::Late(self.deadline)
        } else {
            Unanswered::Deadline(self.deadline)
        }
    }

    /// A connection that failed: closed or reset by the daemon, or any other error, which is logged with the socket.
    fn lost(&self, error: &io::Error) -> Unanswered {
        self.stopped(error);
        self.gone()
    }

    /// Logs an error other than the daemon closing its end, with the socket.
    fn stopped(&self, error: &io::Error) {
        if !matches!(
            error.kind(),
            ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::NotConnected
        ) {
            tracing::warn!(path = %self.path.display(), %error, "the co daemon's socket failed mid-call");
        }
    }

    /// A connection that ended with no answer: lost once the whole ask was sent, since the daemon may have acted on
    /// it, and else no daemon answering.
    fn gone(&self) -> Unanswered {
        if self.sent {
            Unanswered::Lost
        } else {
            Unanswered::NotRunning
        }
    }
}
