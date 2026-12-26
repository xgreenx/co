//! The process that connected a socket, by the kernel's handle on it.

use std::env;
use std::os::fd::AsFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{self, Command};

use co_sys::Process;

/// Set in the child: the socket it connects to before it exits.
const SOCKET: &str = "CO_CONNECTED_TEST_SOCKET";
/// The test the child runs, in its child part.
const TEST: &str = "connected::a_peer_that_exited_is_no_process";

#[test]
fn a_running_peer_is_its_process_with_its_version_now() {
    let (one, _other) = UnixStream::pair().expect("a socket");
    let own = Process(process::id().cast_signed());
    let version = own.version().expect("its version");
    assert_eq!(Process::connected(one.as_fd()).expect("the peer"), (own, version));
}

/// Break: take the version without a look at the handle, once another process has the pid.
#[test]
fn a_peer_that_exited_is_no_process() {
    if let Some(socket) = env::var_os(SOCKET) {
        UnixStream::connect(socket).expect("a connection");
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("s");
    let listener = UnixListener::bind(&path).expect("a socket");
    let ended = Command::new(env::current_exe().expect("this test binary"))
        .args(["--exact", TEST])
        .env(SOCKET, &path)
        .status()
        .expect("the child");
    assert!(ended.success());
    let (stream, _) = listener.accept().expect("its connection");

    let why = Process::connected(stream.as_fd()).expect_err("a peer that exited");

    assert!(why.raw_os_error() != Some(92), "a kernel without the handle: {why}");
}
