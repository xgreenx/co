//! Which server of the compiler's cache a run compiles in.

use co_run::{
    CachePort,
    Listener,
    SlowServer,
};

const SLOW: Listener = Listener {
    pid: 71,
    since: None,
    cache: true,
    background: true,
};
const FAST: Listener = Listener {
    background: false,
    ..SLOW
};
const OTHER: Listener = Listener {
    cache: false,
    ..FAST
};

/// Breaks: keep a server in the background class; take a port of another program; or leave one that compiles as it should.
#[test]
fn a_run_passes_by_a_cache_in_the_background_class() {
    let cases: [(&[Listener], u16); 6] = [
        (&[], 4228),
        (&[FAST], 4228),
        (&[OTHER], 4228),
        (&[SLOW], 4229),
        (&[SLOW, SLOW, OTHER, FAST], 4231),
        (&[SLOW; 8], 4228),
    ];
    for (listeners, port) in cases {
        let taken = CachePort::from(4228, |port| {
            listeners.get(usize::from(port - 4228)).copied()
        });
        let slow = (listeners.first() == Some(&SLOW)).then_some(SlowServer {
            port: 4228,
            pid: 71,
            since: None,
            taken: port,
        });
        assert_eq!(taken, CachePort { port, slow }, "{listeners:?}");
    }
}
