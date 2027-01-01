//! co-staff's suite: the staff's agents, cards and sessions, a stopped session resumed, a harness member's launcher, the
//! check that a CLI's local service refuses a call without a token, and the environment of a woken session.

mod agent;
mod card;
mod doorbell;
mod guard;
mod judge;
mod launcher;
mod lay;
mod list;
#[cfg(target_os = "macos")]
mod macos {
    mod guard;
}
mod profile;
mod resume;
mod wake;
