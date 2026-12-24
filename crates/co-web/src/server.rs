//! The server: it takes each connection of its socket and answers the one request on it.

use std::io;
use std::mem;
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::time::{Duration, Instant};

use co_core::Site;
use co_core::daemon::Daemon;
use co_messages::word::LONGEST;
use co_watch::request::{Bodies, Connection, RequestError, RequestHead};
use co_watch::slots::Slots;

use crate::answer::Answer;
use crate::door::{Door, PAGE, STEPS};
use crate::files::File;
use crate::question::{NoAnswer, Question, Shared};
use crate::site::Admits as _;

/// The most connections served at once; past them the next waits in the kernel's queue until one ends.
pub const CONNECTIONS: usize = 16;
/// The largest head read: the request line and every header.
const HEAD_MAX: usize = 8 * 1024;
/// The largest body read at the door, which answers any browser: a passkey's longest number, what its browser says of it
/// and a signature.
const BODY_MAX: usize = 4 * 1024;
/// The largest press read: the owner's longest text, whose letters take up to 4 bytes each, and the fields around it.
const PRESS_MAX: usize = 4 * LONGEST + BODY_MAX;
/// Where the daemon's routes stand among the paths.
const ANSWERS: &str = "/answers/";
/// How long a connection has to send its head.
const HEAD_DEADLINE: Duration = Duration::from_secs(5);
/// How long an answer may take to write, over a slow phone too.
const ANSWER_DEADLINE: Duration = Duration::from_secs(30);

/// The server of the owner's page.
pub struct Server<D> {
    site: Site,
    bodies: Bodies,
    slots: Slots,
    daemon: D,
    shared: Shared,
}

impl<D: Daemon + Sync> Server<D> {
    /// The server of the page at `site`, which asks `daemon`.
    pub fn new(site: Site, daemon: D) -> Server<D> {
        Server {
            site,
            bodies: Bodies::new(CONNECTIONS * PRESS_MAX),
            slots: Slots::new(CONNECTIONS),
            daemon,
            shared: Shared::default(),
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

    /// The answer to the request on `connection`.
    fn take(&self, connection: &mut Connection<UnixStream>) -> Result<Answer, RequestError> {
        let head = RequestHead::read(connection, HEAD_MAX)?;
        let posts = head.method() == "POST";
        if !posts {
            head.bodiless()?;
        }
        if !self.site.admits(&head)? {
            return Ok(Answer::Forbidden);
        }
        match head.method() {
            "GET" => self.get(&head),
            "POST" if self.site.sent(&head)? => self.post(connection, head),
            "POST" => Ok(Answer::Forbidden),
            _ => Ok(Answer::NotFound),
        }
    }

    /// The daemon's answer to the route that the path names, else the file it names, whatever its query says.
    ///
    /// A question another site's page sends is refused before the daemon hears it: the browser would keep the answer
    /// from that page, but the connection and the daemon would be busy all the same.
    fn get(&self, head: &RequestHead) -> Result<Answer, RequestError> {
        let door = Door {
            head,
            daemon: &self.daemon,
        };
        let (path, query) = head.path().split_once('?').unwrap_or((head.path(), ""));
        let Some(name) = path.strip_prefix(ANSWERS) else {
            let path = match path {
                "/" => match door.lets(true)? {
                    Ok(true) => path,
                    Ok(false) => PAGE,
                    Err(reason) => return Ok(Answer::Without(reason)),
                },
                path if path.starts_with(STEPS) => PAGE,
                path => path,
            };
            return Ok(File::at(path).map_or(Answer::NotFound, Answer::File));
        };
        if head.one("sec-fetch-site")?.is_some_and(|site| site != "same-origin") {
            return Ok(Answer::Forbidden);
        }
        let Some(question) = Question::named(name) else {
            return Ok(Answer::NotFound);
        };
        if let Some(shut) = door.shut()? {
            return Ok(shut);
        }
        // Whoever names gzip with a weight gets the answer as it is.
        let names_gzip = |takes: &str| takes.split(',').any(|one| one.trim() == "gzip");
        let gzip = question.packs() && head.one("accept-encoding")?.is_some_and(names_gzip);
        let answer = question.ask(query, &self.daemon, &self.shared);
        // A wait for a change is long enough for the browser's sign-in to end meanwhile.
        if matches!(question, Question::Follow)
            && let Some(shut) = door.shut()?
        {
            return Ok(shut);
        }
        Ok(answer.map_or_else(
            |reason| {
                tracing::debug!(?question, %reason, "co web: a question has no answer");
                Answer::Without(reason)
            },
            |text| Answer::Json { text, gzip },
        ))
    }

    /// The answer to what a page of this site sends.
    fn post(&self, connection: &mut Connection<UnixStream>, mut head: RequestHead) -> Result<Answer, RequestError> {
        let length = head.length(match head.path() {
            "/press" => PRESS_MAX,
            _ => BODY_MAX,
        })?;
        let mut reserved = self.bodies.reserve();
        let body = connection.body(mem::take(&mut head.rest), length, &mut reserved)?;
        let door = Door {
            head: &head,
            daemon: &self.daemon,
        };
        if let Some(step) = head.path().strip_prefix(STEPS) {
            return door.step(step, &body);
        }
        match head.path() {
            "/press" => {
                let answer = door.press(&body);
                // Without an answer of the daemon too: it may have written it all the same.
                if !matches!(
                    answer,
                    Err(_) | Ok(Answer::Forbidden | Answer::Without(NoAnswer::Unfit))
                ) {
                    self.shared.forget();
                }
                answer
            }
            _ => Ok(Answer::NotFound),
        }
    }
}
