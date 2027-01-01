//! The port finder of the service check, which runs `/usr/sbin/lsof`, the macOS path the harness uses.

use std::net::TcpListener;

use co_core::Pid;
use co_staff::harness::guard::ListeningPorts;

#[test]
fn the_finder_lists_a_port_this_process_opened() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = listener.local_addr().expect("its address").port();

    let ports = Pid::own().listening_ports().expect("lsof lists the ports");

    assert!(ports.contains(&port), "{ports:?} holds {port}");
}
