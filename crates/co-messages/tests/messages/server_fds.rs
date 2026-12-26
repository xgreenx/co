//! The daemon's socket when its process runs out of descriptors: macOS drops the connection it could not accept, but
//! the server waits and answers the next once some close, and never stops serving.

use std::{
    io::{
        Read,
        Write,
    },
    net::Shutdown,
    os::unix::net::{
        UnixListener,
        UnixStream,
    },
    path::Path,
    sync::Arc,
    thread,
    time::Duration,
};

use co_core::daemon::{
    Caller,
    Handler,
    Reply,
    Request,
};
use co_fixtures::crowded::{
    At,
    Crowded,
};
use co_messages::server::{
    Limits,
    Server,
};
use serde_json::value::RawValue;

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

/// Break, on Linux: go on at once from a connection whose peer took the last descriptor.
#[test]
fn a_server_out_of_descriptors_answers_the_next_connection_once_some_close() {
    let test = "server_fds::a_server_out_of_descriptors_answers_the_next_connection_once_some_close";
    let Some(process) = Crowded::child(test) else {
        return;
    };
    let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = folder.path().join("co.sock");
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}"));
    let echo: Arc<dyn Handler> = Arc::new(Echo);
    let server =
        Arc::new(Server::of([echo], Limits::DAEMON).unwrap_or_else(|e| panic!("{e}")));
    thread::spawn(move || server.serve(&listener));

    // Once it answered, the listener waits in its next accept, by which Linux takes one connection more.
    answers(&path, "before the descriptors went");
    let knock = process.knock(&At::Unix(&path));
    process.turned_away();
    drop(knock);

    answers(&path, "after the descriptors came back");
}

/// Asks the server at `path` and reads its answer. Returns once the server closed its end: a descriptor that came free
/// later would take the connection that has to find none.
fn answers(path: &Path, ask: &str) {
    let mut client = UnixStream::connect(path).unwrap_or_else(|e| panic!("{e}"));
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap_or_else(|e| panic!("{e}"));
    let request = Request {
        route: ECHO.to_owned(),
        ask,
    };
    let mut line = serde_json::to_vec(&request).unwrap_or_else(|e| panic!("{e}"));
    line.push(b'\n');
    client.write_all(&line).unwrap_or_else(|e| panic!("{e}"));
    client
        .shutdown(Shutdown::Write)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut reply = String::new();
    client
        .read_to_string(&mut reply)
        .unwrap_or_else(|e| panic!("{e}"));
    let reply: Reply<String> =
        serde_json::from_str(&reply).unwrap_or_else(|e| panic!("{e}: {reply:?}"));
    assert!(
        matches!(&reply, Reply::Answer(answer) if answer == ask),
        "{reply:?}"
    );
}
