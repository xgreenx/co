//! The daemon's socket: a request is answered by its route's handler for the process on the other end, in order;
//! a connection that asks too much is refused or closed.

use std::{
    io::{
        self,
        BufRead,
        BufReader,
        Read,
        Write,
    },
    net::Shutdown,
    os::unix::net::{
        UnixListener,
        UnixStream,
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

use co_core::daemon::{
    Caller,
    Handler,
    Reply,
    Request,
    Stamped,
};
use co_github::Part;
#[cfg(target_os = "macos")]
use co_messages::server::Peer;
use co_messages::server::{
    Limits,
    Server,
    ServerError,
};
use co_sys::Process;
#[cfg(target_os = "macos")]
use nix::sys::socket::audit_token_t;
use serde::{
    Deserialize,
    Serialize,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

const ECHO: &str = "test.echo";
const HOLD: &str = "test.hold";

/// What the test handler answers: the process on the socket and the ask it read.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Echoed {
    pid: i32,
    pid_version: i32,
    ask: String,
}

/// Answers `test.echo` at once; answers `test.hold` once it is let go, after saying it holds one.
struct Echo {
    holding: Sender<()>,
    release: Mutex<Receiver<()>>,
    /// The asks whose answers reached their caller.
    reached: Sender<String>,
}

impl Handler for Echo {
    fn routes(&self) -> &'static [&'static str] {
        &[ECHO, HOLD]
    }

    fn handle(
        &self,
        caller: &Caller,
        route: &str,
        ask: &RawValue,
    ) -> Reply<Box<RawValue>> {
        if route == HOLD {
            self.holding.send(()).unwrap_or_else(|e| panic!("{e}"));
            let release = self.release.lock().unwrap_or_else(|e| panic!("{e}"));
            release.recv().unwrap_or_else(|e| panic!("{e}"));
        }
        let ask: String = match serde_json::from_str(ask.get()) {
            Ok(ask) => ask,
            Err(error) => return Reply::Refused(error.to_string()),
        };
        let echoed = Echoed {
            pid: caller.pid,
            pid_version: caller.pid_version,
            ask,
        };
        Reply::Answer(to_raw_value(&echoed).unwrap_or_else(|e| panic!("{e}")))
    }

    fn reached(&self, route: &str, answer: &RawValue) {
        let echoed: Echoed =
            serde_json::from_str(answer.get()).unwrap_or_else(|e| panic!("{e}"));
        self.reached
            .send(format!("{route} {} for {}", echoed.ask, Part::here()))
            .ok();
    }
}

impl Echoed {
    /// The answer to `ask` from [`CALLER`] for itself.
    fn of(ask: &str) -> Reply<Echoed> {
        Reply::Answer(Echoed {
            pid: CALLER.pid,
            pid_version: CALLER.pid_version,
            ask: ask.to_owned(),
        })
    }
}

/// A server over the test handler, with the sender that lets a held request go and the receiver told when one holds.
struct Bench {
    server: Arc<Server>,
    release: Sender<()>,
    held: Receiver<()>,
    /// The asks whose answers reached their caller, each with its route and the part that works then.
    reached: Receiver<String>,
}

const CALLER: Caller = Caller {
    pid: 4242,
    pid_version: 7,
};

impl Bench {
    fn of(limits: Limits) -> Bench {
        let (holding, held) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (sender, reached) = mpsc::channel();
        let echo: Arc<dyn Handler> = Arc::new(Echo {
            holding,
            release: Mutex::new(released),
            reached: sender,
        });
        let server = Server::of([echo], limits).unwrap_or_else(|e| panic!("{e}"));
        Bench {
            server: Arc::new(server),
            release,
            held,
            reached,
        }
    }

    /// A client on one end of a socket pair whose other end the server answers for [`CALLER`].
    fn connected(&self) -> Client {
        let (client, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
        self.answer(end, CALLER);
        Client::of(client)
    }

    /// A client that asked `route` before the server began to answer it, so no idle clock runs ahead of its first
    /// request.
    fn connected_after(&self, route: &str, ask: &str) -> Client {
        let (client, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
        let mut client = Client::of(client);
        client.ask(route, ask);
        self.answer(end, CALLER);
        client
    }

    fn answer(&self, end: UnixStream, caller: Caller) {
        let server = Arc::clone(&self.server);
        thread::spawn(move || server.answer(end, &caller));
    }

    /// A client on one end of a socket pair whose other end the server answers for [`CALLER`], with each line the
    /// server logs while answering it sent to the receiver.
    fn logged(&self) -> (Client, Receiver<String>) {
        let (client, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
        let (sender, logged) = mpsc::channel();
        let writer = Logged(Arc::new(Mutex::new(sender)));
        let server = Arc::clone(&self.server);
        thread::spawn(move || {
            let subscriber = tracing_subscriber::fmt()
                .with_writer(move || writer.clone())
                .with_ansi(false)
                .finish();
            tracing::subscriber::with_default(subscriber, || server.answer(end, &CALLER))
        });
        (Client::of(client), logged)
    }

    /// Waits for the handler to hold a request.
    fn holds(&self) {
        self.held
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// Waits for the handler to hold a request, then lets it go.
    fn let_go(&self) {
        self.holds();
        self.release.send(()).unwrap_or_else(|e| panic!("{e}"));
    }
}

/// Sends each line the server logs to the test.
#[derive(Clone)]
pub(crate) struct Logged(pub(crate) Arc<Mutex<Sender<String>>>);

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

struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Client {
    /// A client whose reads fail after ten seconds, so a server that never answers fails the test.
    fn of(stream: UnixStream) -> Client {
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap_or_else(|e| panic!("{e}"));
        Client {
            reader: BufReader::new(stream.try_clone().unwrap_or_else(|e| panic!("{e}"))),
            writer: stream,
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        self.writer
            .write_all(bytes)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn ask(&mut self, route: &str, ask: &str) {
        self.send(&Request {
            route: route.to_owned(),
            ask: ask.to_owned(),
        });
    }

    /// Asks `route` as a co client does, naming the `deadline` it waits for the answer.
    fn ask_within(&mut self, route: &str, ask: &str, deadline: Duration) {
        let request = Request {
            route: route.to_owned(),
            ask: ask.to_owned(),
        };
        let mut line = serde_json::to_vec(&Stamped::of(request, deadline))
            .unwrap_or_else(|e| panic!("{e}"));
        line.push(b'\n');
        self.write(&line);
    }

    fn send<Q: Serialize>(&mut self, request: &Request<Q>) {
        let mut line = serde_json::to_vec(request).unwrap_or_else(|e| panic!("{e}"));
        line.push(b'\n');
        self.write(&line);
    }

    fn reply(&mut self) -> Reply<Echoed> {
        let mut line = String::new();
        self.reader
            .read_line(&mut line)
            .unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    }

    /// Whether the next reply refuses, naming `why`.
    fn refused(&mut self, why: &str) -> bool {
        matches!(self.reply(), Reply::Refused(reason) if reason.contains(why))
    }

    /// Ends the connection itself, not this descriptor of it alone: a program that another test starts meanwhile holds a
    /// copy of each until it runs.
    fn hangs_up(self) {
        self.writer
            .shutdown(Shutdown::Both)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    /// Whether the server closed the connection: a read finds its end.
    fn closed(&mut self) -> bool {
        let mut rest = Vec::new();
        self.reader
            .read_to_end(&mut rest)
            .unwrap_or_else(|e| panic!("{e}"))
            == 0
    }
}

#[test]
fn a_request_is_answered_by_its_routes_handler_for_the_caller_the_socket_names() {
    let mut client = Bench::of(Limits::DAEMON).connected();
    client.ask(ECHO, "ünïcode \"quoted\"");
    assert_eq!(client.reply(), Echoed::of("ünïcode \"quoted\""));
}

#[test]
fn requests_on_one_connection_are_answered_in_order_and_a_bad_one_is_refused_without_closing_it()
 {
    let mut client = Bench::of(Limits::DAEMON).connected();
    client.ask(ECHO, "first");
    client.ask("msg.nothing", "second");
    client.write(b"{\"route\": \"test.echo\"}\n");
    client.write(b"not json\n");
    client.ask(ECHO, "last");
    assert_eq!(client.reply(), Echoed::of("first"));
    assert!(client.refused("no route msg.nothing"));
    assert!(client.refused("no request: missing field `ask`"));
    assert!(client.refused("no request"));
    assert_eq!(client.reply(), Echoed::of("last"));
}

/// Break: close it without a word, so that the caller cannot know whether the daemon acted.
#[test]
fn a_connection_whose_peer_cannot_be_read_hears_why_and_is_closed() {
    let (client, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
    let server = Arc::clone(&Bench::of(Limits::DAEMON).server);
    let old = io::Error::new(io::ErrorKind::Unsupported, "co needs a later kernel");
    thread::spawn(move || server.turn_away(end, &old));
    let mut client = Client::of(client);
    client.ask(ECHO, "who am I");
    assert!(client.refused("can't tell who calls: co needs a later kernel"));
    assert!(client.closed());
}

#[test]
fn a_line_past_the_limit_is_refused_and_the_connection_closed() {
    let limits = Limits {
        line: 64,
        ..Limits::DAEMON
    };
    let mut client = Bench::of(limits).connected();
    client.ask(ECHO, "fits");
    client.ask(ECHO, &"x".repeat(64));
    assert_eq!(client.reply(), Echoed::of("fits"));
    assert!(client.refused("at most 64 bytes"));
    assert!(client.closed());
}

#[test]
fn a_connection_idle_past_its_limit_is_closed() {
    let limits = Limits {
        idle: Duration::from_millis(20),
        ..Limits::DAEMON
    };
    let mut client = Bench::of(limits).connected_after(ECHO, "once");
    assert_eq!(client.reply(), Echoed::of("once"));
    assert!(client.closed());
}

#[test]
fn a_request_its_handler_holds_holds_no_other_connection() {
    let bench = Bench::of(Limits::DAEMON);
    let mut waiting = bench.connected();
    waiting.ask(HOLD, "held");
    bench.holds();
    let mut other = bench.connected();
    other.ask(ECHO, "meanwhile");
    assert_eq!(other.reply(), Echoed::of("meanwhile"));
    bench.release.send(()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(waiting.reply(), Echoed::of("held"));
}

/// Breaks: tell the handler before the reply is written, or for one past its caller's deadline, and what a caller that
/// hung up never read counts as read; do what follows an answer for no part.
#[test]
fn a_handler_hears_of_each_answer_that_reached_its_waiting_caller_alone() {
    let bench = Bench::of(Limits::DAEMON);
    let mut hung_up = bench.connected();
    hung_up.ask(HOLD, "hung up");
    bench.holds();
    // Only now: macOS sets no read timeout on a socket whose other end is closed, so the server would read no request.
    hung_up.hangs_up();
    bench.release.send(()).unwrap_or_else(|e| panic!("{e}"));
    let mut client = bench.connected();
    client.ask_within(HOLD, "late", Duration::ZERO);
    bench.let_go();
    assert_eq!(client.reply(), Echoed::of("late"));
    client.write(b"no request\n");
    assert!(client.refused("no request"));
    client.ask(ECHO, "read");
    assert_eq!(client.reply(), Echoed::of("read"));
    let first = bench.reached.recv_timeout(Duration::from_secs(10));
    assert_eq!(first.as_deref(), Ok("test.echo read for route test.echo"));
}

/// Break: `Server::dispatch` times no answer; no line names the route its caller gave up on.
#[test]
fn an_answer_past_its_callers_deadline_is_logged_with_its_route_and_one_within_it_is_not()
{
    let bench = Bench::of(Limits::DAEMON);
    let (mut client, logged) = bench.logged();
    client.ask_within(HOLD, "within a minute", Duration::from_secs(60));
    bench.let_go();
    assert_eq!(client.reply(), Echoed::of("within a minute"));
    client.ask(HOLD, "with no deadline");
    bench.let_go();
    assert_eq!(client.reply(), Echoed::of("with no deadline"));
    // A caller that waits no time at all: the held answer comes after its deadline.
    client.ask_within(HOLD, "late", Duration::ZERO);
    bench.let_go();
    assert_eq!(client.reply(), Echoed::of("late"));

    // The server logs an answer before it writes the reply, so every line is in by now.
    let warned: Vec<String> = logged.try_iter().collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
    let pid = format!("pid={}", CALLER.pid);
    for field in [
        "after its caller's deadline",
        "route=test.hold",
        &pid,
        "took=",
        "deadline=0ns",
    ] {
        assert!(warned[0].contains(field), "{field} in {}", warned[0]);
    }
}

#[test]
fn a_route_two_handlers_name_has_no_owner_and_refuses_the_server() {
    let echo = || -> Arc<dyn Handler> {
        Arc::new(Echo {
            holding: mpsc::channel().0,
            release: Mutex::new(mpsc::channel().1),
            reached: mpsc::channel().0,
        })
    };
    let refused = Server::of([echo(), echo()], Limits::DAEMON).err();
    assert!(
        matches!(refused, Some(ServerError::Twice(ECHO))),
        "{refused:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_pid_version_past_two_to_the_31_names_its_process_as_libbsm_does() {
    let mut token = audit_token_t::default();
    token.val[5] = 4242;
    token.val[7] = 0x8000_0001;
    assert_eq!(
        Caller::of_token(&token),
        Caller {
            pid: 4242,
            pid_version: i32::MIN + 1,
        }
    );
}

#[test]
fn a_served_socket_names_each_caller_by_its_process_and_closes_a_connection_past_the_limit()
 {
    let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = folder.path().join("co.sock");
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}"));
    let limits = Limits {
        connections: 1,
        ..Limits::DAEMON
    };
    let bench = Bench::of(limits);
    let server = Arc::clone(&bench.server);
    thread::spawn(move || server.serve(&listener));

    let mut first =
        Client::of(UnixStream::connect(&path).unwrap_or_else(|e| panic!("{e}")));
    first.ask(HOLD, "held");
    bench.holds();
    let mut second =
        Client::of(UnixStream::connect(&path).unwrap_or_else(|e| panic!("{e}")));
    assert!(
        second.closed(),
        "a connection past the limit is closed unanswered"
    );

    bench.release.send(()).unwrap_or_else(|e| panic!("{e}"));
    let pid = i32::try_from(std::process::id()).unwrap_or_else(|e| panic!("{e}"));
    match first.reply() {
        Reply::Answer(echoed) => {
            assert_eq!(echoed.pid, pid, "the caller is this test's process");
            assert_eq!(
                Some(echoed.pid_version),
                Process(pid).version(),
                "as it runs now"
            );
            assert_eq!(echoed.ask, "held");
        }
        Reply::Refused(reason) => panic!("refused: {reason}"),
    }
}
