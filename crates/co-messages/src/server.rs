//! The co daemon's socket: each connection's requests answered in order, one JSON line each way, by the handler that
//! owns the request's route, for the process the socket's peer names.

use std::{
    collections::HashMap,
    io::{
        self,
        BufRead,
        BufReader,
        Read,
        Write,
    },
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::daemon::{
    self,
    Caller,
    Handler,
    Reply,
    Request,
    Stamp,
};
use co_github::{
    Part,
    Work,
};
#[cfg(target_os = "linux")]
use co_sys::Process;
#[cfg(target_os = "macos")]
use nix::sys::socket::audit_token_t;
use serde_json::value::RawValue;
use thiserror::Error;

use crate::unaccepted::Unaccepted;

/// How much one connection may take of the daemon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest request line in bytes, its newline included.
    pub line: usize,
    /// How long a connection may sit between requests before the daemon closes it.
    pub idle: Duration,
    /// How many connections the daemon answers at once; one more is closed unanswered.
    pub connections: usize,
}

impl Limits {
    /// The daemon's own: a message's text runs to some hundred KiB, so no request without files nears 4 MiB; a standing
    /// wait per member and the calls in flight stay far under 256 connections. A socket whose requests carry files adds
    /// their bytes to the line.
    pub const DAEMON: Limits = Limits {
        line: 4 << 20,
        idle: Duration::from_secs(30),
        connections: 256,
    };
}

/// Why a server cannot be built from its handlers.
#[derive(Debug, Error)]
pub enum ServerError {
    /// Two handlers name one route, so a request on it has no one owner.
    #[error("route {0} is named by two handlers")]
    Twice(&'static str),
}

/// The daemon's socket server: each route's handler and the limits every connection is held to.
pub struct Server {
    routes: HashMap<&'static str, Arc<dyn Handler>>,
    limits: Limits,
    open: AtomicUsize,
}

impl Server {
    /// The server answering each route its handler names; a route named twice refuses.
    pub fn of(
        handlers: impl IntoIterator<Item = Arc<dyn Handler>>,
        limits: Limits,
    ) -> Result<Server, ServerError> {
        let mut routes = HashMap::new();
        for handler in handlers {
            for &route in handler.routes() {
                if routes.insert(route, Arc::clone(&handler)).is_some() {
                    return Err(ServerError::Twice(route));
                }
            }
        }
        Ok(Server {
            routes,
            limits,
            open: AtomicUsize::new(0),
        })
    }

    /// Accepts connections on `listener` until it fails, answering each on a thread of its own for the process its
    /// peer names. A connection past [`Limits::connections`] is closed unanswered; one whose peer cannot be read hears why.
    pub fn serve(self: Arc<Self>, listener: &UnixListener) -> io::Result<()> {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => {
                    Unaccepted::outlast(error)?;
                    continue;
                }
            };
            Part::here().does(|| self.takes(stream))?;
        }
        Ok(())
    }

    /// Answers the connection `stream` on a thread of its own.
    fn takes(self: &Arc<Self>, stream: UnixStream) -> io::Result<()> {
        let Some(slot) = Slot::take(self) else {
            tracing::warn!(
                open = self.limits.connections,
                "co daemon: a connection past the limit was closed"
            );
            return Ok(());
        };
        let caller = match Caller::peer(&stream) {
            Err(error) if Unaccepted::of(&error) == Unaccepted::ForNow => {
                // Linux names the peer by a descriptor: without one left it waits as an accept does.
                drop(stream);
                return Unaccepted::outlast(error);
            }
            caller => caller,
        };
        let pid = caller.as_ref().map_or(0, |caller| caller.pid);
        let server = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("co connection".to_owned())
            .spawn(move || {
                Work::of_this_thread();
                let answered = match &caller {
                    Ok(caller) => server.answer(stream, caller),
                    Err(error) => server.turn_away(stream, error),
                };
                if let Err(error) = answered {
                    tracing::warn!(pid, %error, "co daemon: a connection failed");
                }
                drop(slot);
            });
        if let Err(error) = spawned {
            // The unspawned closure dropped the connection and its slot with it.
            tracing::warn!(pid, %error, "co daemon: no thread for a connection");
        }
        Ok(())
    }

    /// Answers `stream`'s requests in order, each for `caller`, until it closes or sits idle past
    /// [`Limits::idle`]. A line past [`Limits::line`] is refused and the connection closed.
    pub fn answer(&self, stream: UnixStream, caller: &Caller) -> io::Result<()> {
        let mut connection = Connection::of(stream, self.limits)?;
        loop {
            match connection.next()? {
                Next::Request(line) => {
                    let Replied { reply, by } = self.reply(caller, &line);
                    let Some((handler, route)) = by else {
                        connection.send(&reply)?;
                        continue;
                    };
                    Part::route(&route).goes_on(|| {
                        connection.send(&reply)?;
                        if let Reply::Answer(answer) = &reply {
                            handler.reached(&route, answer);
                        }
                        Ok::<_, io::Error>(())
                    })?;
                }
                Next::TooLong => {
                    let reason = format!(
                        "a request is one line of at most {} bytes",
                        self.limits.line
                    );
                    return connection.send(&Reply::Refused(reason));
                }
                Next::Closed => return Ok(()),
            }
        }
    }

    /// Refuses the first request on `stream`, whose peer cannot be read for `error`, and closes it.
    pub fn turn_away(&self, stream: UnixStream, error: &io::Error) -> io::Result<()> {
        tracing::warn!(%error, "co daemon: a connection's peer cannot be read");
        let mut connection = Connection::of(stream, self.limits)?;
        match connection.next()? {
            Next::Request(_) | Next::TooLong => connection.send(&Reply::Refused(
                format!("the daemon can't tell who calls: {error}"),
            )),
            Next::Closed => Ok(()),
        }
    }

    /// The reply to one request line from `caller`: its route's handler's, or a refusal naming why none answers.
    fn reply(&self, caller: &Caller, line: &[u8]) -> Replied<'_> {
        let stamp: Stamp = match serde_json::from_slice(line) {
            Ok(stamp) => stamp,
            Err(error) => return Replied::refused(format!("no request: {error}")),
        };
        if let Err(other) = stamp.check(daemon::build()) {
            return Replied::refused(other.to_string());
        }
        let request: Request<Box<RawValue>> = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => return Replied::refused(format!("no request: {error}")),
        };
        self.dispatch(caller, request, stamp.deadline)
    }

    /// The answer of the handler that owns `request`'s route, for `caller`. A handler that took longer than the
    /// `deadline` the caller waits is logged with its route, the caller and how long it took, since the caller gave
    /// up on the answer before it came.
    fn dispatch(
        &self,
        caller: &Caller,
        request: Request<Box<RawValue>>,
        deadline: Option<Duration>,
    ) -> Replied<'_> {
        let Some(handler) = self.routes.get(request.route.as_str()) else {
            return Replied::refused(format!("no route {}", request.route));
        };
        let started = Instant::now();
        let reply = Part::route(&request.route)
            .does(|| handler.handle(caller, &request.route, &request.ask));
        let took = started.elapsed();
        if let Some(deadline) = deadline.filter(|deadline| took > *deadline) {
            tracing::warn!(
                route = %request.route,
                pid = caller.pid,
                ?took,
                ?deadline,
                "co daemon: an answer came after its caller's deadline"
            );
            return Replied { reply, by: None };
        }
        Replied {
            reply,
            by: Some((&**handler, request.route)),
        }
    }
}

/// The reply to one request.
struct Replied<'s> {
    reply: Reply<Box<RawValue>>,
    /// The handler that gave it and the route, while the caller still waits for it.
    by: Option<(&'s dyn Handler, String)>,
}

impl Replied<'_> {
    /// The server's own refusal, for `reason`.
    fn refused(reason: String) -> Self {
        Replied {
            reply: Reply::Refused(reason),
            by: None,
        }
    }
}

/// One of the server's [`Limits::connections`], held while its connection is answered.
struct Slot(Arc<Server>);

impl Slot {
    /// A free slot of `server`'s, or none while all are taken.
    fn take(server: &Arc<Server>) -> Option<Slot> {
        let limit = server.limits.connections;
        server
            .open
            .try_update(Ordering::AcqRel, Ordering::Acquire, |open| {
                (open < limit).then_some(open + 1)
            })
            .ok()
            .map(|_| Slot(Arc::clone(server)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What a connection holds next.
enum Next {
    /// One request line, its newline included.
    Request(Vec<u8>),
    /// A line past the limit.
    TooLong,
    /// The client closed it, or it sat idle past the limit; a line cut short by the close is dropped.
    Closed,
}

/// One client's socket, one descriptor: its request lines in, its reply lines out.
struct Connection {
    reader: BufReader<UnixStream>,
    limits: Limits,
}

impl Connection {
    fn of(stream: UnixStream, limits: Limits) -> io::Result<Connection> {
        stream.set_read_timeout(Some(limits.idle))?;
        Ok(Connection {
            reader: BufReader::new(stream),
            limits,
        })
    }

    /// The next request line, read only as far as the limit.
    fn next(&mut self) -> io::Result<Next> {
        let mut line = Vec::new();
        let limit = u64::try_from(self.limits.line).unwrap_or(u64::MAX);
        match (&mut self.reader).take(limit).read_until(b'\n', &mut line) {
            Ok(_) if line.ends_with(b"\n") => Ok(Next::Request(line)),
            Ok(read) if read == self.limits.line => Ok(Next::TooLong),
            Ok(_) => Ok(Next::Closed),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(Next::Closed)
            }
            Err(error) => Err(error),
        }
    }

    /// Writes one reply line.
    fn send(&mut self, reply: &Reply<Box<RawValue>>) -> io::Result<()> {
        let mut line = serde_json::to_vec(reply).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut writer: &UnixStream = self.reader.get_ref();
        writer.write_all(&line)
    }
}

/// The process on the other end of a daemon connection.
pub trait Peer: Sized {
    /// The connected process, from the kernel's record of the socket's peer.
    fn peer(stream: &UnixStream) -> io::Result<Self>;

    /// The process an audit token names.
    #[cfg(target_os = "macos")]
    fn of_token(token: &audit_token_t) -> Self;
}

impl Peer for Caller {
    #[cfg(target_os = "macos")]
    fn peer(stream: &UnixStream) -> io::Result<Caller> {
        use nix::sys::socket::{
            getsockopt,
            sockopt::LocalPeerToken,
        };

        Ok(Caller::of_token(&getsockopt(stream, LocalPeerToken)?))
    }

    #[cfg(target_os = "macos")]
    fn of_token(token: &audit_token_t) -> Caller {
        // libbsm's `audit_token_to_pid` and `audit_token_to_pidversion` read words 5 and 7 as C ints; the pid
        // version wraps negative after some months of uptime, which is still the same process's version.
        Caller {
            pid: token.val[5].cast_signed(),
            pid_version: token.val[7].cast_signed(),
        }
    }

    #[cfg(target_os = "linux")]
    fn peer(stream: &UnixStream) -> io::Result<Caller> {
        use std::os::fd::AsFd as _;

        let (process, pid_version) = Process::connected(stream.as_fd())?;
        Ok(Caller {
            pid: process.0,
            pid_version,
        })
    }
}
