//! The port finder on macOS: `lsof` of one pid lists the TCP ports that pid listens on.

use std::net::TcpListener;

use co_core::Pid;
use co_staff::harness::guard::ListeningPorts as _;

/// A port this process listens on shows in the finder's list of its own pid.
#[test]
fn the_finder_lists_a_port_the_process_listens_on() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback socket");
    let port = listener.local_addr().expect("its address").port();
    let own = Pid(i32::try_from(std::process::id()).expect("a pid fits an i32"));

    let ports = own.listening_ports().expect("lsof lists the ports");

    assert!(ports.contains(&port), "{port} not among {ports:?}");
}
