//! Each read of a setting, told to the one listener a long-running job names at its start.

use std::path::Path;
use std::sync::OnceLock;

/// What a read of a setting found.
#[derive(Clone, Copy, Debug)]
pub enum Seen<'t> {
    /// The file's text.
    Text(&'t [u8]),
    /// A file stood there; only that it stood was read.
    Stands,
    /// No file stood there.
    Missing,
}

/// Where a setting was read from.
#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// The disk.
    Disk,
    /// Origin's main.
    Main,
}

/// Hears each read of a setting: where from, its path, and what it found.
pub type Listener = fn(Source, &Path, Seen<'_>);

/// The listener of this process. Every `Build` reads through here, the fresh ones a daemon part makes too.
static LISTENER: OnceLock<Listener> = OnceLock::new();

/// Names the listener of this process; one named before stays.
pub fn listen(listener: Listener) {
    LISTENER.get_or_init(|| listener);
}

/// Tells the listener, where there is one, that a read of `path` from `source` found `seen`.
pub(crate) fn heard(source: Source, path: &Path, seen: Seen<'_>) {
    if let Some(listener) = LISTENER.get() {
        listener(source, path, seen);
    }
}
