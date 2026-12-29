//! When a file last changed, and whether it did since the last look at it, without reading it.

use std::{
    fs,
    fs::Metadata,
    io,
    os::unix::fs::MetadataExt,
    path::Path,
    time::SystemTime,
};
#[cfg(target_os = "linux")]
use std::{
    thread,
    time::Duration,
};

use jiff::Timestamp;
#[cfg(target_os = "linux")]
use rustix::time::{
    ClockId,
    Timespec,
    clock_getres,
    clock_gettime,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::IfThere as _;

/// A file's identity, length and last write: another one means that its text may differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    /// Its device and its number there.
    file: (u64, u64),
    /// Its length in bytes.
    pub length: u64,
    written: SystemTime,
}

impl FileStamp {
    /// How the file at `path` stands; none where there is none.
    pub fn of(path: &Path) -> io::Result<Option<FileStamp>> {
        let file = fs::metadata(path).if_there()?;
        file.as_ref().map(FileStamp::told_by).transpose()
    }

    /// How the file that `file` tells of stands. It returns once each further write gets a later time, so what is read of
    /// the file from then on is what the stamp stands for.
    pub fn told_by(file: &Metadata) -> io::Result<FileStamp> {
        let written = file.modified()?;
        #[cfg(target_os = "linux")]
        FileStamp::outlast(written);
        Ok(FileStamp {
            file: (file.dev(), file.ino()),
            length: file.len(),
            written,
        })
    }

    /// Waits until no write gets the time `written` any more. Linux takes a file's time from a clock that moves in steps of
    /// a few milliseconds. Only a file written in the present step waits, for the rest of it.
    #[cfg(target_os = "linux")]
    #[expect(
        clippy::disallowed_methods,
        reason = "nothing announces a step of the system's clock"
    )]
    fn outlast(written: SystemTime) {
        let since = |time: Timespec| Duration::try_from(time).unwrap_or_default();
        let is_now = || {
            let step =
                SystemTime::UNIX_EPOCH + since(clock_gettime(ClockId::RealtimeCoarse));
            // A time still to come was set by hand: no write of now gets it.
            step <= written && written <= SystemTime::now()
        };
        while is_now() {
            thread::sleep(since(clock_getres(ClockId::RealtimeCoarse)));
        }
    }
}

/// A file's last change as an instant.
pub trait LastChange {
    /// When it last changed; none where the system keeps no such time.
    fn changed(&self) -> Option<Timestamp>;
}

impl LastChange for Metadata {
    fn changed(&self) -> Option<Timestamp> {
        Timestamp::try_from(self.modified().ok()?).ok()
    }
}
