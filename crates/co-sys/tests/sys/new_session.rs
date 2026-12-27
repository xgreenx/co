//! A child in a session of its own.

use std::{
    io,
    process::{
        Child,
        Command,
    },
};

use co_sys::NewSession;

/// The session `child` belongs to, as `getsid` answers it.
trait Session {
    fn session(&self) -> libc::pid_t;
}

impl Session for Child {
    fn session(&self) -> libc::pid_t {
        let pid = libc::pid_t::try_from(self.id()).expect("a pid fits pid_t");
        // SAFETY: getsid takes a pid by value and reads no memory of this process.
        let session = unsafe { libc::getsid(pid) };
        assert_ne!(
            session,
            -1,
            "getsid({pid}) failed: {}",
            io::Error::last_os_error()
        );
        session
    }
}

/// A child started with `new_session` leads a new session, so it has no controlling terminal to read; one started
/// without it stays in the test's session. Break: drop the `setsid` from `new_session`, and the child's session is the
/// test's.
#[test]
fn a_child_started_in_a_new_session_leads_it() {
    let alone = Command::new("/bin/sleep")
        .arg("30")
        .new_session()
        .spawn()
        .expect("sleep starts");
    let beside = Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .expect("sleep starts");
    let (leader, session, shared) = (alone.id(), alone.session(), beside.session());
    for mut child in [alone, beside] {
        child.kill().expect("the child stops");
        child.wait().expect("the child is reaped");
    }
    assert_eq!(u32::try_from(session).ok(), Some(leader));
    assert_ne!(shared, session);
}
