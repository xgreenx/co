//! A value that a running service goes by.

use std::sync::{
    Arc,
    atomic::{
        AtomicUsize,
        Ordering,
    },
};

use co_core::Live;

/// Breaks, each in turn: give a clone a value of its own; tell of the same value; tell before the new one counts.
#[test]
fn who_shares_a_value_goes_by_the_new_one_and_hears_of_it_once() {
    let live = Live::from(1);
    let shared = live.clone();
    let heard = Arc::new(AtomicUsize::new(0));
    let (told, reads) = (Arc::clone(&heard), live.clone());
    live.on_change(move || {
        assert_eq!(*reads.now(), 2, "the new one counts by then");
        told.fetch_add(1, Ordering::Relaxed);
    });
    let turn = shared.now();

    assert!(!live.take(1));
    assert_eq!(heard.load(Ordering::Relaxed), 0);
    assert!(live.take(2));
    assert!(!shared.take(2));

    assert_eq!(
        (*shared.now(), *turn),
        (2, 1),
        "a turn keeps what it began with"
    );
    assert_eq!(heard.load(Ordering::Relaxed), 1);
}
