//! The server: it takes each connection of its socket and answers the one request on it.

use std::io;
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::{Duration, Instant};

use co_core::daemon::Daemon;
use co_watch::request::{Connection, RequestError, RequestHead};
use co_watch::slots::Slots;

use crate::answer::Answer;
use crate::files::File;
use crate::follow::Follower;
use crate::question::Question;

/// The most connections served at once; past them the next waits in the kernel's queue until one ends.
pub const CONNECTIONS: usize = 16;
/// The largest head read: the request line and every header.
const HEAD_MAX: usize = 8 * 1024;
/// Where the daemon's routes stand among the paths.
const ANSWERS: &str = "/answers/";
/// How long a connection has to send its head.
const HEAD_DEADLINE: Duration = Duration::from_secs(5);
/// How long an answer may take to write, over a slow phone too.
const ANSWER_DEADLINE: Duration = Duration::from_secs(30);

/// The server of the owner's page.
pub struct Server<D> {
    host: String,
    slots: Slots,
    daemon: D,
    follower: Follower,
}

impl<D: Daemon + Sync> Server<D> {
    /// The server that asks `daemon`, for requests to the page at `host`: its name as a browser sends it, with its port
    /// where the address has one.
    pub fn new(host: String, daemon: D) -> Server<D> {
        Server {
            host,
            slots: Slots::new(CONNECTIONS),
            daemon,
            follower: Follower::default(),
        }
    }

    /// Serves `listener` until accepting fails, each connection on its own thread, at most [`CONNECTIONS`] at once.
    pub fn serve(&self, listener: &UnixListener) -> io::Error {
        thread::scope(|scope| {
            loop {
                let (slot, _) = self.slots.take();
                match listener.accept() {
                    Ok((stream, _)) => {
                        scope.spawn(move || {
                            self.answer(stream);
                            drop(slot);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => drop(slot),
                    Err(e) => break e,
                }
            }
        })
    }

    /// Reads one request off `stream` and answers it.
    fn answer(&self, stream: UnixStream) {
        let mut connection = Connection::new(stream, Instant::now() + HEAD_DEADLINE);
        let answer = self.take(&mut connection).unwrap_or_else(|reason| {
            tracing::debug!(%reason, "co web: refused a request");
            Answer::BadRequest
        });
        if let Err(error) = connection.answer(&answer.bytes(), Instant::now() + ANSWER_DEADLINE) {
            tracing::debug!(%error, "co web: an answer was not taken");
        }
    }

    /// The answer to the request on `connection`: the daemon's to the route its path names, else the file it names,
    /// whatever its query says.
    ///
    /// A name of a stranger's that leads here would make the stranger's page one of this origin, so another `Host` gets
    /// nothing. A question another site's page sends is refused before the daemon hears it: the browser would keep the
    /// answer from that page, but the connection and the daemon would be busy all the same.
    fn take(&self, connection: &mut Connection<UnixStream>) -> Result<Answer, RequestError> {
        let head = RequestHead::read(connection, HEAD_MAX)?;
        head.bodiless()?;
        if !head
            .one("host")?
            .is_some_and(|host| host.eq_ignore_ascii_case(&self.host))
        {
            return Ok(Answer::Forbidden);
        }
        if head.method() != "GET" {
            return Ok(Answer::NotFound);
        }
        let (path, query) = head.path().split_once('?').unwrap_or((head.path(), ""));
        let Some(name) = path.strip_prefix(ANSWERS) else {
            return Ok(File::at(path).map_or(Answer::NotFound, Answer::File));
        };
        if head.one("sec-fetch-site")?.is_some_and(|site| site != "same-origin") {
            return Ok(Answer::Forbidden);
        }
        let Some(question) = Question::named(name) else {
            return Ok(Answer::NotFound);
        };
        Ok(question.ask(query, &self.daemon, &self.follower).map_or_else(
            |reason| {
                tracing::debug!(?question, %reason, "co web: a question has no answer");
                Answer::Without(reason)
            },
            Answer::Json,
        ))
    }
}
