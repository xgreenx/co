//! A test that never ends.

use std::sync::mpsc::channel;

#[test]
fn a_test_that_hangs() {
    let (_open, never) = channel::<()>();
    tracing_subscriber::fmt().with_test_writer().init();
    tracing::info!("it said this before it hung");
    never.recv().expect("never");
}
