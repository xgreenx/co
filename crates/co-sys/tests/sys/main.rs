//! co-sys's suite: a file's lock, a child in a session of its own, macOS's notifications, what is read of a process, a
//! disk's space and a thread below the others.

mod file_lock;
mod new_session;
#[cfg(target_os = "macos")]
mod notifications;
mod process_entry;
mod space;
#[cfg(target_os = "macos")]
mod thread;
