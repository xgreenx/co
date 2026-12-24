//! A stand-in for Slack on a port of this machine: it answers each method with what a test laid down, and hands the
//! other end of a connection to the test.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use co_slack::{APP_TOKEN, BOT_TOKEN, Slack, SlackHost, SlackSelf};
use tempfile::TempDir;
use tungstenite::WebSocket;

/// The stand-in.
pub struct MadeUp {
    port: u16,
    folder: TempDir,
    heard: Receiver<Request>,
    sockets: Receiver<WebSocket<TcpStream>>,
}

/// A call that reached it.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// `GET /api/users.list?limit=200`.
    pub line: String,
    /// The `Authorization` header.
    pub bearer: String,
}

/// An answer: the status, a header, and the body.
#[derive(Clone, Copy)]
pub struct Reply(pub u16, pub &'static str, pub &'static str);

/// The answers left for each method and its query, the last one again and again.
type Replies = Arc<Mutex<BTreeMap<&'static str, Vec<Reply>>>>;

impl MadeUp {
    /// One that answers `replies`: a method with the query it is asked with, and its answers in turn.
    pub fn with(replies: &[(&'static str, &[Reply])]) -> MadeUp {
        let folder = TempDir::new().expect("a folder");
        fs::write(folder.path().join(APP_TOKEN), "xapp-made-up\n").expect("a token");
        fs::write(folder.path().join(BOT_TOKEN), "xoxb-made-up\n").expect("a token");
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = listener.local_addr().expect("its address").port();
        let replies: Replies = Arc::new(Mutex::new(
            replies
                .iter()
                .map(|(asked, answers)| (*asked, answers.to_vec()))
                .collect(),
        ));
        let (hears, heard) = mpsc::channel();
        let (opens, sockets) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (replies, hears, opens) = (Arc::clone(&replies), hears.clone(), opens.clone());
                thread::spawn(move || MadeUp::serve(stream, port, &replies, &hears, &opens));
            }
        });
        MadeUp {
            port,
            folder,
            heard,
            sockets,
        }
    }

    fn serve(
        mut stream: TcpStream,
        port: u16,
        replies: &Replies,
        hears: &Sender<Request>,
        opens: &Sender<WebSocket<TcpStream>>,
    ) {
        let mut start = [0; 9];
        while stream.peek(&mut start).expect("a request") < start.len() {}
        if &start == b"GET /link" {
            opens.send(tungstenite::accept(stream).expect("a WebSocket")).ok();
            return;
        }
        let mut lines = BufReader::new(&stream).lines().map(|line| line.expect("a line"));
        let line = lines.next().expect("a request line");
        let line = line.trim_end_matches(" HTTP/1.1").to_owned();
        let bearer = lines
            .take_while(|line| !line.is_empty())
            .find_map(|line| line.strip_prefix("Authorization: ").map(str::to_owned));
        let asked = line.split_once("/api/").expect("a method").1.to_owned();
        let Reply(status, header, body) = {
            let mut replies = replies.lock().expect("the replies");
            let left = replies
                .get_mut(asked.as_str())
                .unwrap_or_else(|| panic!("no reply for {asked}"));
            match left.len() {
                1 => left[0],
                _ => left.remove(0),
            }
        };
        let bearer = bearer.unwrap_or_default();
        hears.send(Request { line, bearer }).ok();
        let body = body.replace("PORT", &port.to_string());
        let length = body.len();
        write!(
            stream,
            "HTTP/1.1 {status} Made Up\r\n{header}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
        .expect("an answer");
    }

    /// The application's folder.
    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    /// The calls to it.
    pub fn slack(&self) -> Slack {
        let curl = PathBuf::from("/usr/bin/curl");
        Slack::open(SlackHost::Loopback(self.port), self.folder(), &curl).expect("the tokens")
    }

    /// The call that came next.
    pub fn heard(&self) -> Request {
        self.heard.recv().expect("a call")
    }

    /// The other end of the connection that came next.
    pub fn socket(&self) -> WebSocket<TcpStream> {
        self.sockets.recv().expect("a connection")
    }
}

/// The application, as the tests' events name it.
pub fn own() -> SlackSelf {
    SlackSelf {
        workspace: "T0EXAMPLE".parse().expect("a workspace"),
        user: "T0EXAMPLE/U0BOT".parse().expect("a user"),
    }
}
