//! The port finder on macOS: `lsof` of one pid lists the addresses that pid listens on.

use std::net::TcpListener;

use co_core::Pid;
use co_staff::harness::guard::ListeningPorts as _;

/// Breaks: take a `*` for loopback or pass over it, and a port that another machine reaches goes unseen; or read no IPv6.
#[test]
fn the_finder_lists_each_address_the_process_listens_on() {
    let listeners = ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0"]
        .map(|address| TcpListener::bind(address).expect("a socket"));
    let own = Pid(i32::try_from(std::process::id()).expect("a pid fits an i32"));

    let addrs = own.listening_ports().expect("lsof lists the addresses");

    for listener in &listeners {
        let bound = listener.local_addr().expect("its address");
        assert!(addrs.contains(&bound), "{bound} not among {addrs:?}");
    }
}
