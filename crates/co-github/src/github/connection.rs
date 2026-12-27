//! Connections to GitHub's API that stay open from one read to the next. They carry reads alone, so a read may be asked
//! again.

use std::{
    ffi::OsStr,
    fmt,
    io::{
        self,
        BufRead as _,
        BufReader,
        ErrorKind,
        Read,
        Write,
    },
    net::{
        SocketAddr,
        TcpStream,
        ToSocketAddrs as _,
    },
    sync::{
        Arc,
        Mutex,
        mpsc::{
            RecvTimeoutError,
            sync_channel,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Env,
    Whole as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustls::{
    ClientConfig,
    ClientConnection,
    RootCertStore,
    StreamOwned,
    crypto::ring,
    pki_types::{
        InvalidDnsNameError,
        ServerName,
    },
};
use rustls_native_certs::load_native_certs;
use serde::{
    Deserialize,
    Serialize,
};

use crate::github::{
    Result,
    asks::Asks,
    error::GitHubError,
    process::DEADLINE,
    rate::Rate,
};

/// How long one address has to take a connection.
const CONNECT: Duration = Duration::from_secs(5);
/// How many connections are kept without a read: two readers with all the queries that go out together.
const KEPT: usize = 16;
/// The most bytes of an answer's head, and of one line between its chunks.
const HEAD: u64 = 64 * 1024;
/// The most headers of an answer.
const HEADERS: usize = 100;
/// The most bytes of a read, with all its pages, as of a run's file. A longer one is refused, never cut.
const BODY: usize = 64 * 1024 * 1024;
/// How many redirects one read follows.
const REDIRECTS: usize = 3;
/// How many pages one read follows: GitHub's longest list, a pull request's files, has 30 of them.
const PAGES: usize = 100;

/// Where the reads go, whom they trust and how long they wait.
#[derive(Clone, Debug)]
pub struct Reach {
    /// The machine's name, which its certificate has to prove.
    pub host: String,
    /// Its port.
    pub port: u16,
    /// Who may vouch for its certificate.
    pub roots: RootCertStore,
    /// How long one read may take with all its pages.
    pub deadline: Duration,
    /// How long a connection is kept without a read. One that a sleep or another network cut off says nothing of it, and
    /// a read on it waits out its deadline.
    pub idle: SignedDuration,
}

impl Reach {
    /// GitHub's API, proven by the certificates that this machine trusts; none in an environment `env` with a proxy, which
    /// `gh` follows.
    pub fn github(env: &Env) -> Result<Reach, ConnectionError> {
        if ["HTTPS_PROXY", "https_proxy"]
            .iter()
            .any(|name| env.0.contains_key(OsStr::new(name)))
        {
            return Err(ConnectionError::Proxy);
        }
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(load_native_certs().certs);
        if roots.is_empty() {
            return Err(ConnectionError::NoRoots);
        }
        Ok(Reach {
            host: "api.github.com".to_owned(),
            port: 443,
            roots,
            deadline: DEADLINE,
            idle: SignedDuration::from_secs(30),
        })
    }

    /// The path that `url` names here; none where it leads elsewhere, since the read carries a token.
    fn path<'a>(&self, url: &'a str) -> Option<&'a str> {
        let rest = url
            .strip_prefix("https://")?
            .strip_prefix(self.host.as_str())?;
        let port = format!(":{}", self.port);
        rest.strip_prefix(port.as_str())
            .unwrap_or(rest)
            .strip_prefix('/')
    }

    /// The addresses of the machine, looked up on a thread of its own: the system sets that no deadline.
    fn addresses(&self, until: Until) -> io::Result<Vec<SocketAddr>> {
        let named = (self.host.clone(), self.port);
        let (tells, told) = sync_channel(1);
        thread::Builder::new()
            .name("co address".to_owned())
            .spawn(move || {
                // Nobody hears one that comes too late.
                tells.send(named.to_socket_addrs().map(Vec::from_iter)).ok();
            })?;
        told.recv_timeout(until.left()?)
            .unwrap_or_else(|error| match error {
                RecvTimeoutError::Timeout => Err(ErrorKind::TimedOut.into()),
                RecvTimeoutError::Disconnected => {
                    Err(io::Error::other("the look-up of the address ended"))
                }
            })
    }
}

/// When a read must have ended.
#[derive(Clone, Copy, Debug)]
struct Until(Instant);

impl Until {
    /// The time left; an error once there is none.
    fn left(self) -> io::Result<Duration> {
        let left = self.0.saturating_duration_since(Instant::now());
        match left.is_zero() {
            true => Err(ErrorKind::TimedOut.into()),
            false => Ok(left),
        }
    }
}

/// A connection whose every wait ends with the read it serves.
struct Timed {
    stream: TcpStream,
    until: Until,
}

impl Timed {
    /// `done`, a wait that ran out named so: the system says that the stream would block.
    fn named<T>(done: io::Result<T>) -> io::Result<T> {
        done.map_err(|error| match error.kind() {
            ErrorKind::WouldBlock => ErrorKind::TimedOut.into(),
            _ => error,
        })
    }
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.until.left()?))?;
        Timed::named(self.stream.read(buf))
    }
}

impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.until.left()?))?;
        Timed::named(self.stream.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Why a read got no answer. None of them names the token.
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    /// The connection did not open, broke, or was too slow.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// GitHub's certificate was not proven, or the encryption failed.
    #[error(transparent)]
    Tls(#[from] rustls::Error),
    /// This machine trusts no certificate that it could show.
    #[error("this machine shows no certificate to trust")]
    NoRoots,
    /// The environment names a proxy.
    #[error("the environment names a proxy, which gh follows")]
    Proxy,
    /// The machine's name is none.
    #[error(transparent)]
    Name(#[from] InvalidDnsNameError),
    /// The answer is no HTTP.
    #[error("the answer is no HTTP: {0}")]
    NoHttp(#[from] httparse::Error),
    /// The answer names its length twice, or not as a number.
    #[error("the answer's length does not read")]
    Length,
    /// The answer breaks off.
    #[error("the answer breaks off")]
    CutShort,
    /// The answer is longer than a read takes.
    #[error("the answer is longer than {BODY} bytes")]
    TooLong,
    /// A redirect or a next page leads away from GitHub's API, or never ends.
    #[error("the answer leads elsewhere")]
    Elsewhere,
}

/// One open connection.
struct Connection {
    wire: BufReader<StreamOwned<ClientConnection, Timed>>,
    /// When its last answer ended, by the clock on the wall: the other one stands still while the machine sleeps.
    since: Timestamp,
}

/// An answer's head, as far as a read needs it.
struct Head {
    status: u16,
    /// Its body's length; none where it comes in chunks or ends with the connection.
    length: Option<usize>,
    chunked: bool,
    /// Whether the connection ends with this answer.
    closes: bool,
    location: Option<String>,
    link: Option<String>,
    rate: Rate,
}

impl Head {
    /// The head at the start of `bytes`, which hold all of it.
    fn of(bytes: &[u8]) -> Result<Head, ConnectionError> {
        let mut headers = [httparse::EMPTY_HEADER; HEADERS];
        let mut response = httparse::Response::new(&mut headers);
        if response.parse(bytes)?.is_partial() {
            return Err(ConnectionError::CutShort);
        }
        let all = |name: &'static str| {
            let named = response
                .headers
                .iter()
                .filter(move |header| header.name.eq_ignore_ascii_case(name));
            named.map(|header| str::from_utf8(header.value).unwrap_or_default().trim())
        };
        let header = |name| all(name).next();
        let mut lengths = all("content-length");
        let length = match (lengths.next(), lengths.next()) {
            (None, _) => None,
            (Some(length), None) => Some(Head::number(length, 10)?),
            (Some(_), Some(_)) => return Err(ConnectionError::Length),
        };
        let chunked = match header("transfer-encoding") {
            None => false,
            Some(coding)
                if coding.eq_ignore_ascii_case("chunked") && length.is_none() =>
            {
                true
            }
            Some(_) => return Err(ConnectionError::Length),
        };
        Ok(Head {
            status: response.code.ok_or(ConnectionError::CutShort)?,
            length,
            chunked,
            closes: response.version != Some(1)
                || header("connection")
                    .is_some_and(|value| value.eq_ignore_ascii_case("close")),
            location: header("location").map(str::to_owned),
            link: header("link").map(str::to_owned),
            rate: Rate::of(header),
        })
    }

    /// A length of digits alone.
    fn number(text: &str, radix: u32) -> Result<usize, ConnectionError> {
        match text.chars().all(|c| c.is_digit(radix)) {
            true => {
                usize::from_str_radix(text, radix).map_err(|_| ConnectionError::Length)
            }
            false => Err(ConnectionError::Length),
        }
    }

    /// The next page's address.
    fn next(&self) -> Option<&str> {
        // An address may hold a comma itself: each link goes from one `<` to the next.
        let mut links = self
            .link
            .as_deref()?
            .split('<')
            .filter_map(|link| link.split_once('>'));
        let (address, _) = links.find(|(_, about)| about.contains("rel=\"next\""))?;
        Some(address)
    }
}

impl Connection {
    /// The first byte of the answer to `request`, waited for.
    fn asks(&mut self, request: &[u8], until: Until) -> io::Result<()> {
        self.wire.get_mut().sock.until = until;
        self.wire.get_mut().write_all(request)?;
        self.wire.get_mut().flush()?;
        match self.wire.fill_buf()?.is_empty() {
            true => Err(ErrorKind::UnexpectedEof.into()),
            false => Ok(()),
        }
    }

    /// One line with its end, of at most [`HEAD`] bytes with what `line` holds already.
    fn line(&mut self, line: &mut Vec<u8>) -> Result<usize, ConnectionError> {
        let room = HEAD.saturating_sub(line.len() as u64);
        let read = self.wire.by_ref().take(room).read_until(b'\n', line)?;
        match line.ends_with(b"\n") {
            true => Ok(read),
            false => Err(ConnectionError::CutShort),
        }
    }

    /// The next `length` bytes, added to `body`.
    fn takes(
        &mut self,
        length: usize,
        body: &mut Vec<u8>,
    ) -> Result<(), ConnectionError> {
        if length > BODY.saturating_sub(body.len()) {
            return Err(ConnectionError::TooLong);
        }
        match self.wire.by_ref().take(length as u64).read_to_end(body)? == length {
            true => Ok(()),
            false => Err(ConnectionError::CutShort),
        }
    }

    /// The answer that began to come, whole.
    fn answer(&mut self) -> Result<(Head, Vec<u8>), ConnectionError> {
        let head = loop {
            let mut head = Vec::new();
            while self.line(&mut head)? > "\r\n".len() {}
            let head = Head::of(&head)?;
            // One of 1xx comes before the answer.
            if head.status >= 200 {
                break head;
            }
        };
        let mut body = Vec::new();
        match head {
            Head {
                status: 204 | 304, ..
            } => {}
            Head { chunked: true, .. } => self.chunks(&mut body)?,
            Head {
                length: Some(length),
                ..
            } => self.takes(length, &mut body)?,
            Head { length: None, .. } => {
                self.wire
                    .by_ref()
                    .take(BODY as u64 + 1)
                    .read_to_end(&mut body)?;
                if body.len() > BODY {
                    return Err(ConnectionError::TooLong);
                }
            }
        }
        Ok((head, body))
    }

    /// The chunks of a body, added to `body`, and what follows the last one.
    fn chunks(&mut self, body: &mut Vec<u8>) -> Result<(), ConnectionError> {
        loop {
            let mut size = Vec::new();
            self.line(&mut size)?;
            let size = str::from_utf8(&size).map_err(|_| ConnectionError::CutShort)?;
            let size =
                Head::number(size.split(';').next().unwrap_or_default().trim(), 16)?;
            if size == 0 {
                while self.line(&mut Vec::new())? > "\r\n".len() {}
                return Ok(());
            }
            self.takes(size, body)?;
            let mut end = Vec::new();
            self.line(&mut end)?;
            if end != b"\r\n" {
                return Err(ConnectionError::Length);
            }
        }
    }
}

/// GitHub's answer to one read that it did not refuse.
pub(crate) struct Reply {
    pub(crate) body: String,
    pub(crate) rate: Rate,
}

/// What GitHub says of a read it refuses.
#[derive(Deserialize)]
struct Refusal {
    message: String,
}

/// A GraphQL query as GitHub takes it.
#[derive(Serialize)]
struct Query<'a> {
    query: &'a str,
    variables: Vars<'a>,
}

/// A query's variables, all of them texts.
struct Vars<'a>(&'a [(&'a str, &'a str)]);

impl Serialize for Vars<'_> {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().copied())
    }
}

/// A route as it stands in a request's first line: a byte that could end it, or that no address holds, is escaped.
struct Target<'a>(&'a str);

impl fmt::Display for Target<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0.bytes() {
            match byte {
                b'!'..=b'~' => write!(f, "{}", char::from(byte))?,
                byte => write!(f, "%{byte:02X}")?,
            }
        }
        Ok(())
    }
}

/// The connections, shared by every thread that reads.
pub struct Connections {
    reach: Reach,
    tls: Arc<ClientConfig>,
    idle: Mutex<Vec<Connection>>,
}

impl Connections {
    /// Connections to `reach`. None is open yet.
    pub fn to(reach: Reach) -> Result<Connections, ConnectionError> {
        #[expect(
            deprecated,
            reason = "ring has no post-quantum key exchange, and is the only cryptography built in"
        )]
        let provider = ring::default_provider();
        let tls = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(reach.roots.clone())
            .with_no_client_auth();
        Ok(Connections {
            reach,
            tls: Arc::new(tls),
            idle: Mutex::default(),
        })
    }

    /// What GitHub answers `asks`, asked with `token`: the pages of a list one after the other. `hears` gets the words on
    /// the limits of each answer, a refusal's too.
    pub(crate) fn read(
        &self,
        asks: &Asks<'_>,
        token: &str,
        mut hears: impl FnMut(Rate),
    ) -> Result<Reply> {
        let until = Until(Instant::now() + self.reach.deadline);
        let failed = |source| GitHubError::Connection {
            what: asks.to_string(),
            source,
        };
        let mut route = asks.route();
        let sent = match asks {
            Asks::Query { query, texts } => Some(Query {
                query,
                variables: Vars(texts),
            }),
            Asks::Route(_) | Asks::Pages(_) => None,
        };
        let sent = sent.map(|query| serde_json::to_string(&query)).transpose();
        let sent = sent.map_err(|error| failed(io::Error::from(error).into()))?;
        let (mut text, mut pages, mut redirects) = (String::new(), 1, 0);
        loop {
            let request = self.request(&route, sent.as_deref(), token);
            let (head, body) =
                self.exchange(request.as_bytes(), until).map_err(failed)?;
            hears(head.rate);
            let body = String::from_utf8_lossy(&body);
            let leads = |url: Option<&str>| {
                let path = url.and_then(|url| self.reach.path(url));
                path.map(str::to_owned)
                    .ok_or_else(|| failed(ConnectionError::Elsewhere))
            };
            match head.status {
                200..=299 => {}
                301 | 302 | 307 | 308 if sent.is_none() && redirects < REDIRECTS => {
                    redirects += 1;
                    route = leads(head.location.as_deref())?;
                    continue;
                }
                300..=399 => return Err(failed(ConnectionError::Elsewhere)),
                status => {
                    let said =
                        serde_json::from_str(&body).map(|Refusal { message }| message);
                    return Err(head.rate.refuses(
                        asks.to_string(),
                        status,
                        said.unwrap_or_default(),
                    ));
                }
            }
            if body.len() > BODY.saturating_sub(text.len()) {
                return Err(failed(ConnectionError::TooLong));
            }
            text.push_str(&body);
            match head.next() {
                Some(_) if matches!(asks, Asks::Pages(_)) && pages == PAGES => {
                    return Err(failed(ConnectionError::TooLong));
                }
                Some(next) if matches!(asks, Asks::Pages(_)) => {
                    pages += 1;
                    redirects = 0;
                    route = leads(Some(next))?;
                    text.push('\n');
                }
                _ => {
                    return Ok(Reply {
                        body: text,
                        rate: head.rate,
                    });
                }
            }
        }
    }

    /// The request for `route`, which sends `sent`.
    fn request(&self, route: &str, sent: Option<&str>, token: &str) -> String {
        let method = if sent.is_some() { "POST" } else { "GET" };
        let route = Target(route);
        let (token, host) = (Target(token), &self.reach.host);
        let length = sent.map(|sent| {
            format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                sent.len()
            )
        });
        format!(
            "{method} /{route} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: co\r\nAccept: application/vnd.github+json\r\n\
             X-GitHub-Api-Version: 2022-11-28\r\nAuthorization: Bearer {token}\r\n{}\r\n{}",
            length.unwrap_or_default(),
            sent.unwrap_or_default(),
        )
    }

    /// The answer to `request`, on a kept connection or a new one. GitHub ends a kept one when it likes, so a request
    /// that got no byte of an answer there goes out once more on a new one.
    fn exchange(
        &self,
        request: &[u8],
        until: Until,
    ) -> Result<(Head, Vec<u8>), ConnectionError> {
        let kept = self
            .kept()
            .and_then(|mut kept| match kept.asks(request, until) {
                Ok(()) => Some(Ok(kept)),
                Err(error) if error.kind() == ErrorKind::TimedOut => Some(Err(error)),
                Err(_) => None,
            });
        let mut connection = match kept {
            Some(kept) => kept?,
            None => {
                let mut new = self.open(until)?;
                new.asks(request, until)?;
                new
            }
        };
        let (head, body) = connection.answer()?;
        let ends = head.closes
            || (head.length.is_none()
                && !head.chunked
                && !matches!(head.status, 204 | 304));
        if !ends && connection.wire.buffer().is_empty() {
            connection.since = Timestamp::now();
            self.keep(connection);
        }
        Ok((head, body))
    }

    /// The connection that was used last, where one still stands.
    fn kept(&self) -> Option<Connection> {
        let now = Timestamp::now();
        let mut idle = self.idle.lock().whole();
        idle.retain(|connection| now.duration_since(connection.since) < self.reach.idle);
        idle.pop()
    }

    fn keep(&self, connection: Connection) {
        let mut idle = self.idle.lock().whole();
        if idle.len() < KEPT {
            idle.push(connection);
        }
    }

    /// A new connection.
    fn open(&self, until: Until) -> Result<Connection, ConnectionError> {
        let mut last = io::Error::from(ErrorKind::NotFound);
        for address in self.reach.addresses(until)? {
            match TcpStream::connect_timeout(&address, until.left()?.min(CONNECT)) {
                Ok(stream) => {
                    stream.set_nodelay(true)?;
                    let name = ServerName::try_from(self.reach.host.clone())?;
                    let tls = ClientConnection::new(self.tls.clone(), name)?;
                    return Ok(Connection {
                        wire: BufReader::new(StreamOwned::new(
                            tls,
                            Timed { stream, until },
                        )),
                        since: Timestamp::now(),
                    });
                }
                Err(error) => last = error,
            }
        }
        Err(last.into())
    }
}
