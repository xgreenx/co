//! The daemon's socket when its process runs out of descriptors: macOS drops the connection it could not accept, but
//! the server waits and answers the next once some close, and never stops serving. The test runs itself in a child, since
//! the descriptor limit is the whole process's.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use co_core::daemon::{Caller, Handler, Reply, Request};
use co_messages::server::{Limits, Server};
use nix::sys::socket::{AddressFamily, SockFlag, SockType, UnixAddr, connect, socket};
use serde_json::value::RawValue;

/// Set in the child this test runs itself in, under a soft limit of 64 descriptors.
const CHILD: &str = "CO_SERVER_FDS_CHILD";
const ECHO: &str = "test.echo";

/// Answers `test.echo` with its ask.
struct Echo;

impl Handler for Echo {
    fn routes(&self) -> &'static [&'static str] {
        &[ECHO]
    }

    fn handle(&self, _: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        Reply::Answer(ask.to_owned())
    }
}

/// Sends each line the daemon logs to the test.
#[derive(Clone)]
struct Logged(Arc<Mutex<Sender<String>>>);

impl Write for Logged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let line = String::from_utf8_lossy(bytes).into_owned();
        self.0
            .lock()
            .map_err(|e| io::Error::other(e.to_string()))?
            .send(line)
            .map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_server_out_of_descriptors_answers_the_next_connection_once_some_close() {
    if std::env::var_os(CHILD).is_none() {
        let test = std::env::current_exe().unwrap_or_else(|e| panic!("{e}"));
        let ran = Command::new("/bin/sh")
            .args(["-c", "ulimit -n 64 && exec \"$0\" --exact \"$1\" --nocapture"])
            .arg(test)
            .arg("server_fds::a_server_out_of_descriptors_answers_the_next_connection_once_some_close")
            .env(CHILD, "1")
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "the child under 64 descriptors: {said}"
        );
        return;
    }

    let (sender, logged) = mpsc::channel();
    let writer = Logged(Arc::new(Mutex::new(sender)));
    tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .init();
    let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = folder.path().join("co.sock");
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}"));
    let echo: Arc<dyn Handler> = Arc::new(Echo);
    let server = Arc::new(Server::of([echo], Limits::DAEMON).unwrap_or_else(|e| panic!("{e}")));
    thread::spawn(move || server.serve(&listener));

    // The client's end is open before every other descriptor is taken: one freed for it later could go to the server's
    // accept instead.
    let lost = socket(AddressFamily::Unix, SockType::Stream, SockFlag::empty(), None).unwrap_or_else(|e| panic!("{e}"));
    let mut held = Vec::new();
    while let Ok(file) = File::open("/dev/null") {
        held.push(file);
    }
    let address = UnixAddr::new(&path).unwrap_or_else(|e| panic!("{e}"));
    connect(lost.as_raw_fd(), &address).unwrap_or_else(|e| panic!("{e}"));
    let warned = logged
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|e| panic!("no warning from the server: {e}"));
    assert!(warned.contains("no connection accepted for now"), "{warned}");
    drop(lost);

    drop(held);
    let mut client = UnixStream::connect(&path)
        .unwrap_or_else(|e| panic!("{e}; the server logged {:?}", logged.try_iter().collect::<Vec<_>>()));
    let request = Request {
        route: ECHO.to_owned(),
        ask: "after the descriptors came back",
    };
    let mut line = serde_json::to_vec(&request).unwrap_or_else(|e| panic!("{e}"));
    line.push(b'\n');
    client.write_all(&line).unwrap_or_else(|e| panic!("{e}"));
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut reply = String::new();
    BufReader::new(&client)
        .read_line(&mut reply)
        .unwrap_or_else(|e| panic!("{e}"));
    let reply: Reply<String> = serde_json::from_str(&reply).unwrap_or_else(|e| panic!("{e}: {reply:?}"));
    assert!(
        matches!(&reply, Reply::Answer(ask) if ask == "after the descriptors came back"),
        "{reply:?}"
    );
}
