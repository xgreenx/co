//! The space a file has for itself on its disk.

#[cfg(target_os = "macos")]
use std::ffi::CString;
use std::io;
#[cfg(target_os = "macos")]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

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
        let mut answer = Answer { length: 0, private: 0 };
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
