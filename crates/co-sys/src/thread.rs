//! The calling thread: its scheduling, lowered below the process's other threads, so its reads yield the CPU to theirs,
//! and the processor time it has used.

use std::{
    io,
    time::Duration,
};

#[cfg(target_os = "macos")]
use libc::qos_class_t;
use rustix::time::{
    ClockId,
    clock_gettime,
};

/// The niceness Linux gives a background thread: the lowest priority.
#[cfg(target_os = "linux")]
const NICEST: libc::c_int = 19;

/// The thread that calls.
#[derive(Clone, Copy, Debug)]
pub struct ThisThread;

impl ThisThread {
    /// The processor time it has used since it started.
    pub fn used() -> Duration {
        Duration::try_from(clock_gettime(ClockId::ThreadCPUTime)).unwrap_or_default()
    }

    /// Lowers the thread below the process's others: to the utility class on macOS, to the lowest niceness on Linux.
    /// macOS's background class is lower still: on a busy machine a thread of it gets almost no CPU.
    #[cfg(target_os = "macos")]
    pub fn background() -> io::Result<()> {
        // SAFETY: the call takes a class and a plain integer and touches no memory of ours; it names the calling thread.
        let set = unsafe {
            libc::pthread_set_qos_class_self_np(qos_class_t::QOS_CLASS_UTILITY, 0)
        };
        if set == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(set))
        }
    }

    /// Lowers the thread below the process's others: to the utility class on macOS, to the lowest niceness on Linux.
    #[cfg(target_os = "linux")]
    pub fn background() -> io::Result<()> {
        // SAFETY: gettid takes no arguments and cannot fail.
        let tid = unsafe { libc::gettid() };
        let who = libc::id_t::try_from(tid)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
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
