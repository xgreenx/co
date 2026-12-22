//! macOS's notifications, posted by the system's `notifyutil`.
#![cfg(target_os = "macos")]

use std::ffi::CString;
use std::process::{self, Command};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use co_sys::Notifications;

/// Break: register for another name, and the wait outlasts the test's bound.
#[test]
fn a_post_after_the_registration_ends_the_wait() {
    let name = format!("example.co.test.{}", process::id());
    let mut heard = Notifications::of(&CString::new(name.as_str()).expect("a name")).expect("a registration");
    let posted = Command::new("/usr/bin/notifyutil").args(["-p", &name]).status();
    assert!(posted.expect("notifyutil runs").success());
    let (ended, end) = mpsc::channel();
    thread::spawn(move || ended.send(heard.wait().is_ok()));
    assert_eq!(end.recv_timeout(Duration::from_secs(10)), Ok(true));
}
