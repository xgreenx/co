//! What only macOS does.

use std::process::Command;

use co_sys::Process;

#[test]
fn a_running_process_has_a_version_and_a_reaped_one_none() {
    let own = i32::try_from(std::process::id()).expect("a pid fits an i32");
    assert!(Process(own).version().is_some());
    let mut child = Command::new("/usr/bin/true").spawn().expect("true runs");
    let pid = i32::try_from(child.id()).expect("a pid fits an i32");
    child.wait().expect("true ends");
    assert_eq!(Process(pid).version(), None);
}
