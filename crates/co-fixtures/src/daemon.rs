//! A daemon a test plays on a real socket.

use std::{
    fs,
    io::{
        BufRead,
        BufReader,
        Write,
    },
    os::{
        fd::AsRawFd as _,
        unix::net::{
            UnixListener,
            UnixStream,
        },
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::daemon::{
    Reply,
    Request,
    Socket,
};
use nix::sys::socket::{
    AddressFamily,
    SockFlag,
    SockType,
    UnixAddr,
    bind,
    socket,
};
use serde::{
    Serialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

/// A daemon's socket path, in a folder short enough for a socket's address that goes with it.
#[derive(Debug)]
pub struct Played {
    folder: TempDir,
}

impl Played {
    /// A new folder, in which nothing listens yet.
    pub fn new() -> Played {
        let folder = tempfile::Builder::new()
            .prefix("co-")
            .tempdir_in("/tmp")
            .expect("a short folder");
        Played { folder }
    }

    /// The socket's path.
    pub fn path(&self) -> PathBuf {
        self.folder.path().join("d.sock")
    }

    /// The socket as a caller asks it.
    pub fn socket(&self) -> Socket {
        Socket::at(self.path()).expect("a short path")
    }

    /// Binds the socket at `path` as `co daemon` does, under a name of its own renamed over the socket's, replacing a
    /// file a stopped daemon left.
    pub fn bind(path: &Path) -> UnixListener {
        let staged = path.with_extension("sock.next");
        let listener = UnixListener::bind(&staged).expect("the socket binds");
        fs::rename(&staged, path).expect("the socket takes its name");
        listener
    }

    /// Leaves at `path` the socket file a stopped listener leaves, which refuses every connect: bound and never
    /// listening. A listener bound and dropped would keep listening while a child that another test spawns at that moment
    /// holds a copy of it, until the child's exec closes it; a connect then reaches it.
    pub fn ended(path: &Path) {
        let socket = socket(
            AddressFamily::Unix,
            SockType::Stream,
            SockFlag::empty(),
            None,
        )
        .expect("a socket");
        let address = UnixAddr::new(path).expect("a short path");
        bind(socket.as_raw_fd(), &address).expect("the socket binds");
    }

    /// Takes one connection on `listener` and its request line.
    pub fn hear(listener: &UnixListener) -> (UnixStream, String) {
        let (stream, _) = listener.accept().expect("a connection");
        let mut line = String::new();
        BufReader::new(&stream)
            .read_line(&mut line)
            .expect("a request line");
        (stream, line)
    }

    /// Takes one connection on `listener` and the route its request line names.
    pub fn take(listener: &UnixListener) -> (UnixStream, String) {
        let (stream, line) = Played::hear(listener);
        let request: Request<IgnoredAny> =
            serde_json::from_str(&line).expect("a request");
        (stream, request.route)
    }

    /// Answers the request `stream` carried.
    pub fn answer<A: Serialize>(mut stream: &UnixStream, answer: &A) {
        let line =
            serde_json::to_string(&Reply::Answer(answer)).expect("a reply serializes");
        stream
            .write_all(format!("{line}\n").as_bytes())
            .expect("the reply is written");
    }
}

impl Default for Played {
    fn default() -> Played {
        Played::new()
    }
}
