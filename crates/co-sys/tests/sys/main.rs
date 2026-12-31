//! co-sys's suite: a file's lock, a child in a session of its own, macOS's notifications, a folder of the user's own
//! and one held open, a regular file by its path, what is read of a process and what it used, a disk's space and a thread below the others.

#[cfg(target_os = "linux")]
mod connected;
mod file_lock;
#[cfg(target_os = "macos")]
mod macos {
    mod background;
    mod cloned;
    mod notifications;
    mod thread;
}
mod new_session;
mod own_folder;
mod plain_file;
mod plain_folder;
mod process_entry;
mod space;
mod spent;
