//! Each read of a setting, told to the one listener a long-running job names at its start.

use std::{
    path::Path,
    sync::OnceLock,
};

/// What a read of a setting found.
#[derive(Clone, Copy, Debug)]
pub enum Seen<'t> {
    /// The file's text on the disk.
    Text(&'t [u8]),
    /// The file's text as origin's main holds it.
    Main(&'t [u8]),
    /// A file stood there; only that it stood was read.
    Stands,
    /// No file stood there.
    Missing,
}

/// The listener of this process. Every `Build` reads through here, the fresh ones a daemon part makes too.
static LISTENER: OnceLock<fn(&Path, Seen<'_>)> = OnceLock::new();

/// Names the listener of this process, which hears the path and the find of each read; one named before stays.
pub fn listen(listener: fn(&Path, Seen<'_>)) {
    LISTENER.get_or_init(|| listener);
}

/// Tells the listener, where there is one, that a read of `path` found `seen`.
pub(crate) fn heard(path: &Path, seen: Seen<'_>) {
    if let Some(listener) = LISTENER.get() {
        listener(path, seen);
    }
}
