//! The server: it takes each connection of its socket and answers the one request on it.

use std::{
    fs::File,
    io,
    mem,
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Way,
    daemon::Daemon,
};
use co_messages::{
    files::{
        Files,
        LARGEST,
        MOST,
        Stored,
    },
    unaccepted::Unaccepted,
    word::LONGEST,
};
use co_page::stream::StreamRoute;
use co_shown::{
    Site,
    Speech,
};
use co_watch::{
    request::{
        Bodies,
        Connection,
        RequestError,
        RequestHead,
    },
    slots::Slots,
};

use crate::{
    answer::{
        Answer,
        Answers as _,
        Told,
    },
    door::{
        Door,
        STEPS,
    },
    follow::PAGES,
    question::{
        NoAnswer,
        Question,
        Shared,
    },
    site::Admits as _,
    speech::{
        Microphone,
        PIECE_MAX,
        Unheard,
    },
    stumble::Stumbles,
    web_page::WebPage,
};

/// The most connections served at once at each door; past them the next waits in the kernel's queue until one ends. Every
/// wait for a change may hold one, and 8 are left for all else.
pub const CONNECTIONS: usize = PAGES + StreamRoute::WAITS + 8;
/// The largest head read: the request line and every header.
const HEAD_MAX: usize = 8 * 1024;
/// The largest body read at the door, which answers any browser: a passkey's longest number, what its browser says of it
/// and a signature.
const BODY_MAX: usize = 4 * 1024;
/// The largest press read: the owner's longest text, whose letters take up to 4 bytes each, the sum and name of each file
/// with it, and the fields around them.
const PRESS_MAX: usize = 4 * LONGEST + MOST * 1024 + BODY_MAX;
/// Where the daemon's routes stand among the paths.
pub(crate) const ANSWERS: &str = "/answers/";
/// How long a connection has to send its head.
const HEAD_DEADLINE: Duration = Duration::from_secs(5);
/// How long an answer may take to write, over a slow phone too.
const ANSWER_DEADLINE: Duration = Duration::from_secs(30);

/// How many files arrive at once.
const UPLOADS: usize = 2;
/// How long a file may take, to come or to go, over a slow phone too.
const FILE_DEADLINE: Duration = Duration::from_secs(600);
/// Where a browser sends a file, and below it each one by its sum.
const FILES: &str = "/files";
/// Where a browser begins a recording, and below it each one by its number: a piece of its sound, its `end` and its
/// `stop`.
const SPEECH: &str = "/speech";
/// Where a browser sends a press.
const PRESS: &str = "/press";
/// Where it asks what the owner's passkey has to sign for one.
const CHALLENGE: &str = "/press/challenge";
/// Where whoever comes from this machine or the owner's network hears which commit's page it serves.
pub(crate) const COMMIT: &str = "/commit";
/// Where a page tells of its own faults.
const STUMBLE: &str = "/stumble";
/// The addresses that the server answers itself. No file of a page stands at one of them or below it.
pub(crate) const OWN: [&str; 7] = [ANSWERS, STEPS, FILES, PRESS, COMMIT, SPEECH, STUMBLE];

/// The server of the owner's page.
pub struct Server<D> {
    site: Site,
    /// What it shows; without one it answers its routes and the steps of the sign-in alone.
    page: Option<WebPage>,
    daemon: D,
    shared: Shared,
    files: Files,
    /// The files that arrive, by both doors: only a signed-in browser's take a place.
    uploads: Slots,
    /// Where the owner's spoken words become text; none for a page without a microphone.
    microphone: Option<Microphone>,
    stumbles: Stumbles,
}

/// What a browser says of the answer it asks for.
trait Asks {
    /// Whether it takes gzip. Whoever names it with a weight gets the answer as it is.
    fn takes_gzip(&self) -> Result<bool, RequestError>;

    /// Whether it holds what carries `tag`; none carries no tag.
    fn holds(&self, tag: Option<&str>) -> Result<bool, RequestError>;
}

impl Asks for RequestHead {
    fn takes_gzip(&self) -> Result<bool, RequestError> {
        Ok(self
            .one("accept-encoding")?
            .is_some_and(|all| all.split(',').any(|one| one.trim() == "gzip")))
    }

    fn holds(&self, tag: Option<&str>) -> Result<bool, RequestError> {
        Ok(self
            .one("if-none-match")?
            .is_some_and(|all| all.split(',').any(|one| Some(one.trim()) == tag)))
    }
}

/// What a request gets.
enum Takes {
    Answer(Answer),
    /// A file of the owner's, read as it goes out.
    File(Stored, File),
}

impl From<Answer> for Takes {
    fn from(answer: Answer) -> Takes {
        Takes::Answer(answer)
    }
}

/// One of the two doors. Each has connections of its own, so that a flood from the internet keeps nobody out who comes
/// from the owner's own network.
struct Doorway<'s, D> {
    server: &'s Server<D>,
    way: Way,
    bodies: Bodies,
}

impl<D: Daemon + Sync> Server<D> {
    /// The server of `page` at `site`, which asks `daemon`, keeps what the owner sends in `files` and hands what the owner
    /// says to the program of `speech`.
    pub fn new(
        site: Site,
        page: Option<WebPage>,
        daemon: D,
        files: Files,
        speech: Option<Speech>,
    ) -> Server<D> {
        Server {
            site,
            page,
            daemon,
            shared: Shared::default(),
            files,
            uploads: Slots::new(UPLOADS),
            microphone: speech.map(Microphone::new),
            stumbles: Stumbles::default(),
        }
    }

    /// Serves `listener`, to which the proxy brings what comes by `way`, until the listener fails: each connection on its
    /// own thread, at most [`CONNECTIONS`] at once.
    pub fn serve(&self, way: Way, listener: &UnixListener) -> io::Error {
        let doorway = &Doorway {
            server: self,
            way,
            bodies: Bodies::new(CONNECTIONS * PRESS_MAX),
        };
        let slots = &Slots::new(CONNECTIONS);
        thread::scope(|scope| {
            loop {
                let (slot, _) = slots.take();
                match listener.accept() {
                    Ok((stream, _)) => {
                        scope.spawn(move || {
                            doorway.answer(stream);
                            drop(slot);
                        });
                    }
                    Err(error) => {
                        drop(slot);
                        if let Err(error) = Unaccepted::outlast(error) {
                            break error;
                        }
                    }
                }
            }
        })
    }
}

impl<D: Daemon + Sync> Doorway<'_, D> {
    /// Reads one request off `stream` and answers it.
    fn answer(&self, stream: UnixStream) {
        let mut connection = Connection::new(stream, Instant::now() + HEAD_DEADLINE);
        let answer = self.take(&mut connection).unwrap_or_else(|reason| {
            tracing::debug!(%reason, "co web: refused a request");
            Takes::Answer(Answer::BadRequest)
        });
        let sent = match answer {
            Takes::Answer(answer) => {
                connection.answer(&answer.bytes(), Instant::now() + ANSWER_DEADLINE)
            }
            Takes::File(stored, mut file) => connection.answer_from(
                &stored.head(),
                &mut file,
                Instant::now() + FILE_DEADLINE,
            ),
        };
        if let Err(error) = sent {
            tracing::debug!(%error, "co web: an answer was not taken");
        }
    }

    /// The answer to the request on `connection`.
    fn take(
        &self,
        connection: &mut Connection<UnixStream>,
    ) -> Result<Takes, RequestError> {
        let head = RequestHead::read(connection, HEAD_MAX)?;
        let posts = head.method() == "POST";
        if !posts {
            head.bodiless()?;
        }
        // A commit of a public repository, so it asks for no owner and no host.
        if self.way == Way::Inside && head.path() == COMMIT && !posts {
            let commit = self.server.page.as_ref().and_then(WebPage::commit);
            return Ok(commit
                .map_or(Answer::NotFound, |commit| Answer::Commit(commit.clone()))
                .into());
        }
        if !self.server.site.admits(self.way, &head)? || !self.answers(&head) {
            return Ok(Answer::Forbidden.into());
        }
        let named = head
            .path()
            .strip_prefix(FILES)
            .and_then(|path| path.strip_prefix('/'));
        match (head.method(), named) {
            ("GET", Some(sum)) => self.file(&head, sum),
            ("GET", None) => self.get(&head).map(Takes::from),
            ("POST", _) if !self.server.site.sent(self.way, &head)? => {
                Ok(Answer::Forbidden.into())
            }
            ("POST", _) if head.path() == FILES => {
                self.receive(connection, &head).map(Takes::from)
            }
            ("POST", _)
                if head.path() == SPEECH || head.path().starts_with("/speech/") =>
            {
                self.speak(connection, &head).map(Takes::from)
            }
            ("POST", _) => self.post(connection, head).map(Takes::from),
            _ => Ok(Answer::NotFound.into()),
        }
    }

    /// The file with the sum in `named`, for a page of this site in a browser that is let in.
    fn file(&self, head: &RequestHead, named: &str) -> Result<Takes, RequestError> {
        if head.one("sec-fetch-site")? != Some("same-origin") {
            return Ok(Answer::Forbidden.into());
        }
        let door = self.door(head);
        if let Some(shut) = door.shut()? {
            return Ok(shut.into());
        }
        let Ok(sum) = named.parse() else {
            return Ok(Answer::NotFound.into());
        };
        let found = self.server.files.get(&sum).and_then(|stored| {
            let path = self.server.files.path(&sum)?;
            let open = |(path, stored)| Ok::<_, io::Error>((File::open(path)?, stored));
            path.zip(stored).map(open).transpose()
        });
        Ok(match found {
            Ok(Some((file, stored))) => Takes::File(stored, file),
            Ok(None) => Answer::NotFound.into(),
            Err(error) => {
                tracing::warn!(%sum, %error, "co web: a file does not read");
                Answer::NotFound.into()
            }
        })
    }

    /// Keeps the file that a page of this site sends, straight to the disk, and answers what it is. The daemon judges the
    /// browser's pass before the first byte of it is read.
    fn receive(
        &self,
        connection: &mut Connection<UnixStream>,
        head: &RequestHead,
    ) -> Result<Answer, RequestError> {
        let length = head.length(usize::try_from(LARGEST).unwrap_or(usize::MAX))?;
        if length == 0 {
            return Ok(Answer::Without(NoAnswer::Unfit));
        }
        let door = self.door(head);
        if let Some(shut) = door.sends()? {
            return Ok(shut);
        }
        let Some(slot) = self.server.uploads.free() else {
            return Ok(Answer::Without(NoAnswer::Arriving));
        };
        connection.until(Instant::now() + FILE_DEADLINE);
        let kept = self
            .server
            .files
            .receive()
            .map_err(RequestError::Kept)
            .and_then(|mut incoming| {
                connection.body_into(&head.rest, length, &mut incoming)?;
                incoming.keep().map_err(RequestError::Kept)
            });
        drop(slot);
        match kept {
            Ok(stored) => Ok(Answer::json(&stored)),
            Err(RequestError::Kept(error)) => {
                tracing::warn!(%error, "co web: a file the owner sent was not kept");
                Ok(Answer::Without(NoAnswer::NotKept))
            }
            Err(error) => Err(error),
        }
    }

    /// Whether the page answers there now. Over the internet the daemon says so before each request, and without its word
    /// nothing answers.
    fn answers(&self, head: &RequestHead) -> bool {
        match self.way {
            Way::Inside => true,
            Way::Internet => self.door(head).answers(),
        }
    }

    fn door<'r>(&'r self, head: &'r RequestHead) -> Door<'r> {
        Door {
            head,
            way: self.way,
            daemon: &self.server.daemon,
        }
    }

    /// The daemon's answer to the route that the path names, else the file it names, whatever its query says.
    ///
    /// A question another site's page sends is refused before the daemon hears it: the browser would keep the answer
    /// from that page, but the connection and the daemon would be busy all the same.
    fn get(&self, head: &RequestHead) -> Result<Answer, RequestError> {
        let door = self.door(head);
        let (path, query) = head.path().split_once('?').unwrap_or((head.path(), ""));
        let Some(name) = path.strip_prefix(ANSWERS) else {
            let Some(page) = &self.server.page else {
                return Ok(Answer::NotFound);
            };
            let file = if path.starts_with(STEPS) {
                Some(page.stranger())
            } else if let Some(open) = page.open(path) {
                Some(open)
            } else {
                match door.lets(path == "/")? {
                    Ok(true) => page.at(path),
                    Ok(false) => Some(page.stranger()),
                    Err(reason) => return Ok(Answer::Without(reason)),
                }
            };
            let Some(file) = file else {
                return Ok(Answer::NotFound);
            };
            if head.holds(file.kept_by())? {
                return Ok(Answer::Same(file));
            }
            let gzip = head.takes_gzip()?;
            return Ok(Answer::File { file, gzip });
        };
        if head
            .one("sec-fetch-site")?
            .is_some_and(|site| site != "same-origin")
        {
            return Ok(Answer::Forbidden);
        }
        if let Some(shut) = door.shut()? {
            return Ok(shut);
        }
        let Some(question) = Question::named(name) else {
            return Ok(Answer::NotFound);
        };
        let gzip = question.packs(query) && head.takes_gzip()?;
        let answer = question.ask(query, &self.server.daemon, &self.server.shared);
        // A wait for a change is long enough for the browser's sign-in to end meanwhile.
        if question.waits()
            && let Some(shut) = door.shut()?
        {
            return Ok(shut);
        }
        let text = match answer {
            Ok(text) => text,
            Err(reason) => {
                tracing::debug!(question = question.name, %reason, "co web: a question has no answer");
                return Ok(Answer::Without(reason));
            }
        };
        let told = Told {
            page_sum: self.server.page.as_ref().map(|page| page.sum().to_owned()),
            speechless: self.server.microphone.is_none(),
        };
        let tagged = question.shares();
        if tagged && head.holds(Some(text.tag()))? {
            return Ok(Answer::SameJson { text, told });
        }
        Ok(Answer::Json {
            text,
            gzip,
            tagged,
            told,
        })
    }

    /// Begins, feeds, ends or stops the owner's recording, for a browser that holds a pass alone.
    fn speak(
        &self,
        connection: &mut Connection<UnixStream>,
        head: &RequestHead,
    ) -> Result<Answer, RequestError> {
        let Some(microphone) = &self.server.microphone else {
            return Ok(Answer::NotFound);
        };
        let length = head.length(PIECE_MAX)?;
        if let Some(shut) = self.door(head).speaks()? {
            return Ok(shut);
        }
        let named = head.path().strip_prefix(SPEECH).unwrap_or_default();
        let mut steps = named.strip_prefix('/').map(|named| named.split('/'));
        let id = steps
            .as_mut()
            .and_then(Iterator::next)
            .map(str::parse::<u64>);
        let heard = match (
            id,
            steps.as_mut().and_then(Iterator::next),
            steps.and_then(|mut rest| rest.next()),
        ) {
            (None, None, None) if length == 0 => microphone
                .listen()
                .map(|listening| Answer::json(&listening)),
            (Some(Ok(id)), None, None) => microphone
                .hear(id, connection, &head.rest, length)
                .map(|()| Answer::Taken),
            (Some(Ok(id)), Some("end"), None) if length == 0 => {
                microphone.end(id).map(|spoken| Answer::json(&spoken))
            }
            (Some(Ok(id)), Some("stop"), None) if length == 0 => {
                microphone.stop(id).map(|()| Answer::Taken)
            }
            _ => return Ok(Answer::NotFound),
        };
        match heard {
            Ok(answer) => Ok(answer),
            Err(Unheard::Gone) => Ok(Answer::NotFound),
            Err(Unheard::Piece | Unheard::Long) => Ok(Answer::Without(NoAnswer::Unfit)),
            Err(Unheard::Request(error)) => Err(error),
            Err(
                error @ (Unheard::Changed(_)
                | Unheard::Behind
                | Unheard::Io(_)
                | Unheard::Failed),
            ) => {
                tracing::warn!(%error, "co web: the microphone heard nothing");
                Ok(Answer::Without(NoAnswer::Unheard))
            }
        }
    }

    /// The answer to what a page of this site sends.
    fn post(
        &self,
        connection: &mut Connection<UnixStream>,
        mut head: RequestHead,
    ) -> Result<Answer, RequestError> {
        let length = head.length(match head.path() {
            PRESS | CHALLENGE => PRESS_MAX,
            _ => BODY_MAX,
        })?;
        let mut reserved = self.bodies.reserve();
        let body = connection.body(mem::take(&mut head.rest), length, &mut reserved)?;
        let door = self.door(&head);
        if let Some(step) = head.path().strip_prefix(STEPS) {
            return door.step(step, &body);
        }
        match head.path() {
            CHALLENGE => door.challenge(&body),
            PRESS => {
                let answer = door.press(&body);
                // Without an answer of the daemon too: it may have written it all the same.
                if !matches!(
                    answer,
                    Err(_) | Ok(Answer::Forbidden | Answer::Without(NoAnswer::Unfit))
                ) {
                    self.server.shared.forget();
                }
                answer
            }
            STUMBLE => {
                if let Some(shut) = door.shut()? {
                    return Ok(shut);
                }
                let Server {
                    page,
                    daemon,
                    stumbles,
                    ..
                } = self.server;
                match page {
                    Some(page) => stumbles.hear(&head, &body, page, daemon),
                    None => Ok(Answer::NotFound),
                }
            }
            _ => Ok(Answer::NotFound),
        }
    }
}
