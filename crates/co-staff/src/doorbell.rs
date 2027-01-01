//! The doorbell: one line on the socket a member's session listens on, which a mod that delivers reads as a
//! ring and answers by delivering the member's unread messages between turns. A ring for another chat, whose process
//! ended, the mod passes on by a message of the app's, which starts that chat. A mod that does so says it when asked: one
//! from before that drops such a ring, and closes the connection of who asks.

use std::{
    fs::{
        self,
        Permissions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        ErrorKind,
        Write,
    },
    os::{
        fd::AsRawFd,
        unix::{
            fs::PermissionsExt,
            net::{
                UnixListener,
                UnixStream,
            },
        },
    },
    path::PathBuf,
    time::Duration,
};

use co_core::{
    CompanySession,
    Home,
    IfThere as _,
    StoreJson,
};
use co_messages::messages::Ring;
use co_sys::OwnFolder as _;
#[cfg(target_vendor = "apple")]
use nix::fcntl::{
    FcntlArg,
    FdFlag,
    fcntl,
};
use nix::sys::{
    socket::{
        AddressFamily,
        SockFlag,
        SockType,
        UnixAddr,
        connect,
        setsockopt,
        socket,
        sockopt,
    },
    time::{
        TimeVal,
        TimeValLike,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

/// The ring's format, which the mod checks before it delivers.
pub const RING_VERSION: u32 = 1;

/// How long a ring waits for the session's socket to take its line.
pub const RING_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a mod that is asked has to answer. One answers within milliseconds; an answer that comes after the connection closed
/// goes to the next one, and ends the mod's listener where that is a ring.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// The longest a ring waits: a send timeout of zero waits without bound, and the system refuses one past its clock.
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);

/// The flags a ring's socket is made with: close-on-exec where the system takes it at `socket()`, so a child another
/// thread spawns during the ring never holds the session's ring connection open.
#[cfg(not(target_vendor = "apple"))]
const SOCKET: SockFlag = SockFlag::SOCK_CLOEXEC;
/// The flags a ring's socket is made with: macOS takes none at `socket()`, so [`Doorbell::open`] sets close-on-exec
/// right after.
#[cfg(target_vendor = "apple")]
const SOCKET: SockFlag = SockFlag::empty();

/// The line a ring writes: `{"v": 1, "to": "<session>"}`, as Python's `json.dumps` writes it.
#[derive(Serialize)]
struct Bell<'s> {
    v: u32,
    to: &'s str,
}

/// What a mod is asked.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Asks {
    /// Whether it passes a ring on.
    Passes,
}

/// The line that asks a mod something: `{"v": 1, "asks": "passes"}`.
#[derive(Serialize)]
struct Question {
    v: u32,
    asks: Asks,
}

/// The line of a mod that passes a ring on: `{"v":1,"passes":true}`.
#[derive(Deserialize)]
struct Answer {
    passes: bool,
}

/// The folder of the sessions' sockets and of their message waits, in the home's cache.
pub const INBOX: &str = "co-inbox";

/// The folder each session listens in, on `<session>.sock`, how long a ring waits there, and how long a question for its answer.
#[derive(Clone, Debug)]
pub struct Doorbell {
    sockets: PathBuf,
    timeout: TimeVal,
    answer: TimeVal,
}

impl Doorbell {
    /// The doorbell of the sessions under `home`: `~/.cache/co-inbox`, where the mod listens.
    pub fn of(home: &Home) -> Doorbell {
        Doorbell {
            answer: Doorbell::within(ANSWER_TIMEOUT),
            ..Doorbell::at(home.cache(INBOX), RING_TIMEOUT)
        }
    }

    /// The doorbell of the sessions listening in `sockets`, each ring's connect and write, and each answer, waiting up to
    /// `timeout`, held between a microsecond and a day.
    pub fn at(sockets: impl Into<PathBuf>, timeout: Duration) -> Doorbell {
        let timeout = Doorbell::within(timeout);
        Doorbell {
            sockets: sockets.into(),
            timeout,
            answer: timeout,
        }
    }

    fn within(timeout: Duration) -> TimeVal {
        let micros = timeout.clamp(Duration::from_micros(1), LONGEST).as_micros();
        TimeVal::microseconds(i64::try_from(micros).unwrap_or(i64::MAX))
    }

    /// Rings `session`, on `<session>.sock` in its folder: whether its socket took the line. Nothing listening, a
    /// socket left by a session that ended and a path that is no socket answer false, as a session that was never
    /// rung, and so does a session whose socket takes no connection or line within the timeout; any failure but
    /// nothing listening is logged.
    pub fn ring(&self, session: &CompanySession) -> bool {
        self.write(session, session)
    }

    /// Writes a ring for `to` on `session`'s socket, as [`Doorbell::ring`] does: whether it took the line.
    fn write(&self, session: &CompanySession, to: &CompanySession) -> bool {
        let bell = Bell {
            v: RING_VERSION,
            to: to.as_str(),
        };
        let rung = (StoreJson { ascii: true })
            .write(&bell)
            .map_err(io::Error::other)
            .and_then(|line| self.open(session)?.write_all((line + "\n").as_bytes()));
        match rung {
            Ok(()) => true,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                false
            }
            Err(error) => {
                tracing::warn!(
                    %session,
                    path = %self.path(session).display(),
                    %error,
                    "co_staff::doorbell::Doorbell::write: the ring failed"
                );
                false
            }
        }
    }

    /// Whether a mod listens for `session`'s rings now: its socket takes a connection, on which no line is written.
    /// The launcher of another harness takes that for a ring.
    pub fn is_heard(&self, session: &CompanySession) -> bool {
        self.open(session).is_ok()
    }

    /// Asks the mod of `session`, and reads its line.
    fn asks(&self, session: &CompanySession) -> io::Result<bool> {
        let question = Question {
            v: RING_VERSION,
            asks: Asks::Passes,
        };
        let line = (StoreJson { ascii: true })
            .write(&question)
            .map_err(io::Error::other)?;
        let mut socket = self.open(session)?;
        setsockopt(&socket, sockopt::ReceiveTimeout, &self.answer)?;
        let mut answer = String::new();
        let read = socket
            .write_all((line + "\n").as_bytes())
            .and_then(|()| BufReader::new(socket).read_line(&mut answer));
        match read {
            Ok(_) => {
                Ok(serde_json::from_str(&answer).is_ok_and(|Answer { passes }| passes))
            }
            // It closed before the line was through.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// The connection a ring to `session` writes its line on, close-on-exec as std and Python make theirs. Its send
    /// timeout is set before the connect: Linux holds a connect to a listener whose backlog is full that long before
    /// it fails, where macOS refuses it at once, and the write waits no longer.
    pub fn open(&self, session: &CompanySession) -> io::Result<UnixStream> {
        let socket = socket(AddressFamily::Unix, SockType::Stream, SOCKET, None)?;
        #[cfg(target_vendor = "apple")]
        fcntl(&socket, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        setsockopt(&socket, sockopt::SendTimeout, &self.timeout)?;
        connect(socket.as_raw_fd(), &UnixAddr::new(&self.path(session))?)?;
        Ok(UnixStream::from(socket))
    }

    /// Listens for `session`'s rings on `<session>.sock`, in a folder and on a socket only this user reaches; a socket
    /// an ended listener left is replaced.
    pub fn listen(&self, session: &CompanySession) -> io::Result<UnixListener> {
        self.sockets.make_own()?;
        fs::set_permissions(&self.sockets, Permissions::from_mode(0o700))?;
        let path = self.path(session);
        fs::remove_file(&path).if_there()?;
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    /// The socket `session` listens on.
    fn path(&self, session: &CompanySession) -> PathBuf {
        self.sockets.join(format!("{session}.sock"))
    }
}

impl Ring for Doorbell {
    fn ring(&self, session: &CompanySession) -> bool {
        Doorbell::ring(self, session)
    }

    fn passes(&self, by: &CompanySession) -> Option<bool> {
        self.asks(by)
            .inspect_err(|error| {
                tracing::info!(
                    session = %by,
                    %error,
                    "co_staff::doorbell::Doorbell::passes: it did not say whether it passes a ring on"
                );
            })
            .ok()
    }

    fn pass(&self, by: &CompanySession, chat: &CompanySession) -> bool {
        self.write(by, chat)
    }
}
