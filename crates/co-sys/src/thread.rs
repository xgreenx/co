//! The calling thread's scheduling: lowered to the background, so its reads yield the disk and CPU to every other
//! thread.

use std::io;

/// The niceness Linux gives a background thread: the lowest priority.
#[cfg(target_os = "linux")]
const NICEST: libc::c_int = 19;

/// The thread that calls.
#[derive(Clone, Copy, Debug)]
pub struct ThisThread;

impl ThisThread {
    /// Lowers the thread to the background: on macOS its CPU and disk reads are throttled under all others', on
    /// Linux it runs at the lowest niceness. Other threads of the process keep their priority.
    #[cfg(target_os = "macos")]
    pub fn background() -> io::Result<()> {
        // SAFETY: setpriority takes plain integers and touches no memory of ours; `who` 0 names the calling thread.
        let set = unsafe { libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, libc::PRIO_DARWIN_BG) };
        if set == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Lowers the thread to the background: on macOS its CPU and disk reads are throttled under all others', on
    /// Linux it runs at the lowest niceness. Other threads of the process keep their priority.
    #[cfg(target_os = "linux")]
    pub fn background() -> io::Result<()> {
        // SAFETY: gettid takes no arguments and cannot fail.
        let tid = unsafe { libc::gettid() };
        let who = libc::id_t::try_from(tid).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // SAFETY: setpriority takes plain integers and touches no memory of ours; on Linux a thread id names that
        // thread alone.
        let set = unsafe { libc::setpriority(libc::PRIO_PROCESS, who, NICEST) };
        if set == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Refuses: on this system the thread keeps its priority.
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn background() -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}
