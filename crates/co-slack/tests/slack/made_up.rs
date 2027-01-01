//! A stand-in for Slack on a port of this machine: it answers each method with what a test laid down, and hands the
//! other end of a connection to the test.

use std::{
    collections::BTreeMap,
    fs,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
        Write as _,
    },
    net::{
        TcpListener,
        TcpStream,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use co_slack::{
    APP_TOKEN,
    BOT_TOKEN,
    Slack,
    SlackHost,
    SlackSelf,
};
use tempfile::TempDir;
use tungstenite::{
    WebSocket,
    handshake::derive_accept_key,
    protocol::Role,
};

/// The stand-in.
pub(crate) struct MadeUp {
    port: u16,
    files: Arc<Mutex<BTreeMap<String, Stored>>>,
    folder: TempDir,
    heard: Receiver<Request>,
    sockets: Receiver<WebSocket<TcpStream>>,
}

/// A call that reached it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// `GET /api/users.list?limit=200`.
    pub line: String,
    /// The `Authorization` header.
    pub bearer: String,
    /// What it sends.
    pub body: String,
}

/// An answer: the status, a header, and the body.
#[derive(Clone, Copy)]
pub(crate) struct Reply(pub u16, pub &'static str, pub &'static str);

/// How long a test waits for the application before it fails.
const LONG: Duration = Duration::from_secs(30);

/// What stands at a file's address: the status, a header, and the bytes.
#[derive(Clone)]
struct Stored(u16, String, Vec<u8>);

/// The answers left for each method and its query, the last one again and again.
type Replies = Arc<Mutex<BTreeMap<&'static str, Vec<Reply>>>>;

/// The end that answers, one for each connection.
#[derive(Clone)]
struct Server {
    port: u16,
    replies: Replies,
    files: Arc<Mutex<BTreeMap<String, Stored>>>,
    hears: Sender<Request>,
    opens: Sender<WebSocket<TcpStream>>,
}

impl Server {
    /// Answers the call of `stream`, or opens the WebSocket it asks for.
    fn serve(&self, mut stream: TcpStream) {
        let mut reader = BufReader::new(&stream);
        let mut next = || {
            let mut line = String::new();
            reader.read_line(&mut line).expect("a line");
            line.trim_end().to_owned()
        };
        let line = next().trim_end_matches(" HTTP/1.1").to_owned();
        let (mut bearer, mut length, mut key) = (String::new(), 0, None);
        loop {
            let header = next();
            match header.split_once(": ") {
                None => break,
                Some(("Authorization", value)) => value.clone_into(&mut bearer),
                Some(("Content-Length", value)) => {
                    length = value.parse().expect("a length")
                }
                Some(("Sec-WebSocket-Key", value)) => {
                    key = Some(derive_accept_key(value.as_bytes()))
                }
                Some(_) => {}
            }
        }
        if let Some(key) = key {
            write!(
                stream,
                "HTTP/1.1 101 Made Up\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {key}\r\n\r\n"
            )
            .expect("a WebSocket");
            self.opens
                .send(WebSocket::from_raw_socket(stream, Role::Server, None))
                .ok();
            return;
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).expect("a body");
        let sent = String::from_utf8(body).expect("UTF-8");
        if let Some((_, path)) = line.split_once("/files/") {
            let files = self.files.lock().expect("the files");
            let gone = Stored(404, String::new(), Vec::new());
            let Stored(status, header, bytes) = files.get(path).unwrap_or(&gone);
            let length = bytes.len();
            write!(
                stream,
                "HTTP/1.1 {status} Made Up\r\n{header}Content-Length: {length}\r\nConnection: close\r\n\r\n"
            )
            .expect("a head");
            // curl ends the call where a file is longer than it takes.
            stream.write_all(bytes).ok();
            self.hears
                .send(Request {
                    line,
                    bearer,
                    body: sent,
                })
                .ok();
            return;
        }
        let asked = line.split_once("/api/").expect("a method").1.to_owned();
        let reply = {
            let mut replies = self.replies.lock().expect("the replies");
            replies
                .get_mut(asked.as_str())
                .map(|left| match left.len() {
                    1 => left[0],
                    _ => left.remove(0),
                })
        };
        // A thread that no test laid down holds nothing, and neither does a place before a message.
        let is_empty = asked.starts_with("conversations.replies?")
            || asked.starts_with("conversations.history?") && asked.contains("&latest=");
        let empty = is_empty.then_some(Reply(200, "", r#"{"ok":true,"messages":[]}"#));
        let Reply(status, header, body) = reply
            .or(empty)
            .unwrap_or_else(|| panic!("no reply for {asked}"));
        self.hears
            .send(Request {
                line,
                bearer,
                body: sent,
            })
            .ok();
        let body = body.replace("PORT", &self.port.to_string());
        let length = body.len();
        write!(
            stream,
            "HTTP/1.1 {status} Made Up\r\n{header}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
        .expect("an answer");
    }
}

impl MadeUp {
    /// One that answers `replies`: a method with the query it is asked with, and its answers in turn.
    pub(crate) fn with(replies: &[(&'static str, &[Reply])]) -> MadeUp {
        let folder = TempDir::new().expect("a folder");
        fs::write(folder.path().join(APP_TOKEN), "xapp-made-up\n").expect("a token");
        fs::write(folder.path().join(BOT_TOKEN), "xoxb-made-up\n").expect("a token");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = listener.local_addr().expect("its address").port();
        let replies = replies
            .iter()
            .map(|(asked, answers)| (*asked, answers.to_vec()));
        let (hears, heard) = mpsc::channel();
        let (opens, sockets) = mpsc::channel();
        let files: Arc<Mutex<BTreeMap<String, Stored>>> = Arc::default();
        let server = Server {
            port,
            files: Arc::clone(&files),
            replies: Arc::new(Mutex::new(replies.collect())),
            hears,
            opens,
        };
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                thread::spawn(move || server.serve(stream));
            }
        });
        MadeUp {
            port,
            files,
            folder,
            heard,
            sockets,
        }
    }

    /// It with the file `bytes` at `path`.
    pub(crate) fn holding(self, path: &str, bytes: &[u8]) -> MadeUp {
        self.answering(path, (200, "".to_owned()), bytes)
    }

    /// It with an answer of this status and header at the file's address `path`.
    pub(crate) fn answering(
        self,
        path: &str,
        (status, header): (u16, String),
        bytes: &[u8],
    ) -> MadeUp {
        let stored = Stored(status, header, bytes.to_owned());
        let mut files = self.files.lock().expect("the files");
        files.insert(path.to_owned(), stored);
        drop(files);
        self
    }

    /// Its port.
    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// The application's folder.
    pub(crate) fn folder(&self) -> &Path {
        self.folder.path()
    }

    /// The calls to it.
    pub(crate) fn slack(&self) -> Slack {
        let curl = PathBuf::from("/usr/bin/curl");
        Slack::open(SlackHost::Loopback(self.port), self.folder(), &curl)
            .expect("the tokens")
    }

    /// The call that came next.
    pub(crate) fn heard(&self) -> Request {
        self.heard.recv_timeout(LONG).expect("a call")
    }

    /// The calls that came since the last look, without waiting for one.
    pub(crate) fn calls(&self) -> Vec<Request> {
        self.heard.try_iter().collect()
    }

    /// The other end of the connection that came next.
    pub(crate) fn socket(&self) -> WebSocket<TcpStream> {
        self.sockets.recv_timeout(LONG).expect("a connection")
    }
}

/// The application, as the tests' events name it.
pub(crate) fn own() -> SlackSelf {
    SlackSelf {
        workspace: "T0EXAMPLE".parse().expect("a workspace"),
        user: "T0EXAMPLE/U0BOT".parse().expect("a user"),
    }
}
