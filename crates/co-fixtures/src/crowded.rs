//! A process that has no descriptor left as a connection comes: macOS drops the connection, Linux keeps it waiting.

use std::{
    env,
    fs::File,
    io,
    net::SocketAddr,
    os::fd::{
        AsRawFd as _,
        OwnedFd,
    },
    path::Path,
    process::Command,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    time::Duration,
};

use co_core::Whole as _;
use nix::sys::socket::{
    SockFlag,
    SockType,
    SockaddrIn,
    SockaddrIn6,
    SockaddrLike,
    UnixAddr,
    connect,
    socket,
};

/// Set in the child a test runs itself in.
const CHILD: &str = "CO_CROWDED_CHILD";

/// How long a listener has to say that it is out of descriptors.
const PATIENCE: Duration = Duration::from_secs(10);

/// A test's own process, which may hold 64 descriptors: the limit is the whole process's, so no other test runs in it.
pub struct Crowded(Receiver<String>);

/// Where a connection goes.
pub enum At<'p> {
    /// The socket at a path.
    Unix(&'p Path),
    /// A port.
    Tcp(SocketAddr),
}

/// A connection that came while every descriptor was taken, and those.
pub struct Knock {
    _connection: OwnedFd,
    _held: Vec<File>,
}

/// Sends each line the process logs.
#[derive(Clone)]
struct Lines(Arc<Mutex<Sender<String>>>);

impl io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let line = String::from_utf8_lossy(bytes).into_owned();
        // Nobody hears the lines after the test's end.
        drop(self.0.lock().whole().send(line));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Crowded {
    /// Runs `test`, the calling test's whole name, in a child of this process. In the child it is the process; in the
    /// parent it is none, once the child has passed.
    pub fn child(test: &str) -> Option<Crowded> {
        if env::var_os(CHILD).is_none() {
            let ran = Command::new("/bin/sh")
                .args(["-c", "ulimit -n 64 && exec \"$0\" --exact \"$1\""])
                .arg(env::current_exe().expect("this program"))
                .arg(test)
                .env(CHILD, "1")
                .output()
                .expect("the child starts");
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(
                ran.status.success() && said.contains("1 passed"),
                "the child: {said}"
            );
            return None;
        }
        let (sender, lines) = mpsc::channel();
        let writer = Lines(Arc::new(Mutex::new(sender)));
        tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .init();
        Some(Crowded(lines))
    }

    /// A connection to the listener at `at`, made while no descriptor is left; they are free again once it is dropped.
    /// Linux takes the first one all the same where the listener already waited in its accept.
    pub fn knock(&self, at: &At<'_>) -> Knock {
        let address: Box<dyn SockaddrLike> = match at {
            At::Unix(path) => Box::new(UnixAddr::new(*path).expect("a socket's address")),
            At::Tcp(SocketAddr::V4(address)) => Box::new(SockaddrIn::from(*address)),
            At::Tcp(SocketAddr::V6(address)) => Box::new(SockaddrIn6::from(*address)),
        };
        // The connection's own end is open before every other descriptor is taken: one freed for it later could go to
        // the listener's accept instead.
        let family = address.family().expect("an address's family");
        let knock =
            socket(family, SockType::Stream, SockFlag::empty(), None).expect("a socket");
        let mut held = Vec::new();
        while let Ok(file) = File::open("/dev/null") {
            held.push(file);
        }
        connect(knock.as_raw_fd(), &*address).expect("a listener");
        Knock {
            _connection: knock,
            _held: held,
        }
    }

    /// Returns once a listener of the process says that it accepts nothing for now.
    pub fn turned_away(&self) {
        while !self
            .0
            .recv_timeout(PATIENCE)
            .expect("the listener's warning")
            .contains("no connection accepted for now")
        {}
    }
}
