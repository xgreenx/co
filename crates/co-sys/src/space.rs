//! The space of a disk: what is free, what a file has for itself, and how a person is told of either.

#[cfg(target_os = "macos")]
use std::ffi::CString;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
use std::{
    fmt,
    io,
    path::Path,
};

use rustix::fs::statvfs;

/// Bytes as a person is told them, in the units of a thousand that macOS and Docker count in: `340 KB`, `61.2 GB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Bytes(pub u64);

impl Bytes {
    /// The bytes of one GB.
    pub const GB: u64 = 1_000_000_000;
}

impl fmt::Display for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let told = match self.0 {
            bytes @ ..1_000 => format!("{bytes} bytes"),
            // The unit is the rounded number's: past 999 KB comes 1 MB, past 999 MB comes 1.0 GB.
            bytes @ ..=999_000 => format!("{} KB", bytes.div_ceil(1_000)),
            bytes @ ..=999_000_000 => format!("{} MB", bytes.div_ceil(1_000_000)),
            bytes => {
                let tenths = bytes.max(Bytes::GB) / (Bytes::GB / 10);
                format!("{}.{} GB", tenths / 10, tenths % 10)
            }
        };
        f.pad(&told)
    }
}

/// The free space of the disk a folder stands on.
pub trait FreeSpace {
    /// The bytes free for this user.
    fn free_space(&self) -> io::Result<u64>;
}

impl FreeSpace for Path {
    fn free_space(&self) -> io::Result<u64> {
        let disk = statvfs(self)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
    }
}

/// The space on disk a file has for itself.
pub trait OwnSpace {
    /// The bytes on disk that no other file shares: a file cloned from another shares every block neither has written
    /// since. A link is not followed. A volume that shares no blocks, and any system but macOS, refuses.
    fn own_space(&self) -> io::Result<u64>;
}

#[cfg(target_os = "macos")]
impl OwnSpace for Path {
    fn own_space(&self) -> io::Result<u64> {
        /// What the call writes: the answer's length, then the one attribute asked for, at the next four bytes.
        #[repr(C, packed(4))]
        struct Answer {
            length: u32,
            private: i64,
        }

        let path = CString::new(self.as_os_str().as_bytes())?;
        let mut asked = libc::attrlist {
            bitmapcount: libc::ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: 0,
            volattr: 0,
            dirattr: 0,
            fileattr: 0,
            forkattr: libc::ATTR_CMNEXT_PRIVATESIZE,
        };
        let mut answer = Answer {
            length: 0,
            private: 0,
        };
        // SAFETY: `path` ends with a zero byte, and `asked` and `answer` live through the call, which writes no more
        // than the size it is given into `answer`, plain integers any bytes are valid for.
        let done = unsafe {
            libc::getattrlist(
                path.as_ptr(),
                (&raw mut asked).cast(),
                (&raw mut answer).cast(),
                size_of::<Answer>(),
                libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW,
            )
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        if usize::try_from(answer.length).ok() != Some(size_of::<Answer>()) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        u64::try_from(answer.private).map_err(io::Error::other)
    }
}

#[cfg(not(target_os = "macos"))]
impl OwnSpace for Path {
    fn own_space(&self) -> io::Result<u64> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}
