//! The port finder on macOS: `lsof` of one pid lists the loopback addresses that pid listens on.

use std::net::TcpListener;

use co_core::Pid;
use co_staff::harness::guard::ListeningPorts as _;

/// A loopback address this process listens on shows in the finder's list of its own pid.
#[test]
fn the_finder_lists_an_address_the_process_listens_on() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback socket");
    let bound = listener.local_addr().expect("its address");
    let own = Pid(i32::try_from(std::process::id()).expect("a pid fits an i32"));

    let addrs = own.listening_ports().expect("lsof lists the addresses");

    assert!(
        addrs
            .iter()
            .any(|addr| addr.port() == bound.port() && addr.ip().is_loopback()),
        "{bound} not among {addrs:?}"
    );
}
