//! The co daemon's socket: each connection's requests answered in order, one JSON line each way, by the handler that
//! owns the request's route, for the process the socket's peer names.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use co_core::daemon::{self, Caller, Handler, Reply, Request, Stamp};
#[cfg(target_os = "macos")]
use nix::sys::socket::audit_token_t;
use serde_json::value::RawValue;
use thiserror::Error;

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
    /// The daemon's own: a message's text runs to some hundred KiB, so no request co sends nears 4 MiB; a standing
    /// wait per member and the calls in flight stay far under 256 connections.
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
    pub fn of(handlers: impl IntoIterator<Item = Arc<dyn Handler>>, limits: Limits) -> Result<Server, ServerError> {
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
    /// peer names. A connection past [`Limits::connections`], or whose peer cannot be read, is closed unanswered.
    pub fn serve(self: Arc<Self>, listener: &UnixListener) -> io::Result<()> {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) => match Refused::of(&error) {
                    Refused::One => continue,
                    Refused::ForNow => {
                        tracing::warn!(%error, "co daemon: no connection accepted for now, trying again");
                        #[expect(
                            clippy::disallowed_methods,
                            reason = "the kernel names no moment when it takes connections again"
                        )]
                        thread::sleep(Refused::WAIT);
                        continue;
                    }
                    Refused::Listener => return Err(error),
                },
            };
            let Some(slot) = Slot::take(&self) else {
                tracing::warn!(
                    open = self.limits.connections,
                    "co daemon: a connection past the limit was closed"
                );
                continue;
            };
            let caller = match Caller::peer(&stream) {
                Ok(caller) => caller,
                Err(error) => {
                    tracing::warn!(%error, "co daemon: a connection's peer cannot be read");
                    continue;
                }
            };
            let server = Arc::clone(&self);
            let spawned = thread::Builder::new()
                .name(format!("co-daemon-{}", caller.pid))
                .spawn(move || {
                    if let Err(error) = server.answer(stream, &caller) {
                        tracing::warn!(pid = caller.pid, %error, "co daemon: a connection failed");
                    }
                    drop(slot);
                });
            if let Err(error) = spawned {
                // The unspawned closure dropped the connection and its slot with it.
                tracing::warn!(pid = caller.pid, %error, "co daemon: no thread for a connection");
            }
        }
        Ok(())
    }

    /// Answers `stream`'s requests in order, each for `caller`, until it closes or sits idle past
    /// [`Limits::idle`]. A line past [`Limits::line`] is refused and the connection closed.
    pub fn answer(&self, stream: UnixStream, caller: &Caller) -> io::Result<()> {
        let mut connection = Connection::of(stream, self.limits)?;
        loop {
            match connection.next()? {
                Next::Request(line) => connection.send(&self.reply(caller, &line))?,
                Next::TooLong => {
                    let reason = format!("a request is one line of at most {} bytes", self.limits.line);
                    return connection.send(&Reply::Refused(reason));
                }
                Next::Closed => return Ok(()),
            }
        }
    }

    /// The reply to one request line from `caller`: its route's handler's, or a refusal naming why none answers.
    fn reply(&self, caller: &Caller, line: &[u8]) -> Reply<Box<RawValue>> {
        let stamp: Stamp = match serde_json::from_slice(line) {
            Ok(stamp) => stamp,
            Err(error) => return Reply::Refused(format!("no request: {error}")),
        };
        if let Err(other) = stamp.check(daemon::build()) {
            return Reply::Refused(other.to_string());
        }
        let request: Request<Box<RawValue>> = match serde_json::from_slice(line) {
            Ok(request) => request,
            Err(error) => return Reply::Refused(format!("no request: {error}")),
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
    ) -> Reply<Box<RawValue>> {
        let Some(handler) = self.routes.get(request.route.as_str()) else {
            return Reply::Refused(format!("no route {}", request.route));
        };
        let started = Instant::now();
        let reply = handler.handle(caller, &request.route, &request.ask);
        let took = started.elapsed();
        if let Some(deadline) = deadline.filter(|deadline| took > *deadline) {
            tracing::warn!(
                route = %request.route,
                pid = caller.pid,
                ?took,
                ?deadline,
                "co daemon: an answer came after its caller's deadline"
            );
        }
        reply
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

/// Why an accept failed, which decides whether the server goes on.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    /// That one connection's: it was aborted, or the call was interrupted.
    One,
    /// The process or the system is out of descriptors or buffers until some close.
    ForNow,
    /// The listener's own.
    Listener,
}

impl Refused {
    /// How long the server waits before it accepts again after [`Refused::ForNow`]: no event tells a process that a
    /// descriptor came free, and the listener stays readable meanwhile, so an accept at once would only fail again.
    const WAIT: Duration = Duration::from_millis(100);

    fn of(error: &io::Error) -> Refused {
        use nix::errno::Errno;

        match error.kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted => return Refused::One,
            io::ErrorKind::OutOfMemory => return Refused::ForNow,
            _ => {}
        }
        match error.raw_os_error().map(Errno::from_raw) {
            Some(Errno::EMFILE | Errno::ENFILE | Errno::ENOBUFS | Errno::ENOMEM) => Refused::ForNow,
            _ => Refused::Listener,
        }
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
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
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
        use nix::sys::socket::{getsockopt, sockopt::LocalPeerToken};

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

    /// Linux names the peer by its pid alone, so the version is 0. [`Walk`](crate::members::Walk), which asks for the
    /// process's version now, then names no member for it.
    #[cfg(target_os = "linux")]
    fn peer(stream: &UnixStream) -> io::Result<Caller> {
        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};

        Ok(Caller {
            pid: getsockopt(stream, PeerCredentials)?.pid(),
            pid_version: 0,
        })
    }
}
