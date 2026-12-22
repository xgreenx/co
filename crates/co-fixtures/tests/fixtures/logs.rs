//! `Warnings`: what a part of a test logs, whatever the other tests' threads do meanwhile.

use std::thread;

use co_fixtures::logs::Warnings;

/// The one line both threads reach.
fn warned() {
    tracing::warn!("the disk is full");
}

/// A line another test's thread reaches first, with no subscriber of its own, is still captured. Break: a capture with
/// no second subscriber alive beside it; `tracing` then keeps that thread's answer, and the line is lost.
#[test]
fn a_line_another_thread_reached_first_is_captured() {
    let (other, said) = Warnings::during(|| {
        let other = thread::spawn(warned).join();
        warned();
        other
    });
    assert!(other.is_ok());
    assert_eq!(said.matches("the disk is full").count(), 1, "{said}");
}
