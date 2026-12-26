//! How busy the machine is.

use std::fmt;
use std::num::NonZeroUsize;
use std::thread;

/// How many threads ran or waited for a core over the last minute, beside the cores there are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// The threads, in the middle of the minute.
    pub threads: f64,
    /// The cores.
    pub cores: NonZeroUsize,
}

impl Load {
    /// That of now; none where the system does not tell it.
    pub fn now() -> Option<Load> {
        let mut threads: libc::c_double = 0.0;
        // SAFETY: the call writes at most the one number it is asked for, for which `threads` has room.
        let told = unsafe { libc::getloadavg(&raw mut threads, 1) };
        let cores = thread::available_parallelism().ok()?;
        (told == 1).then_some(Load { threads, cores })
    }
}

/// `12.4 on 10 cores`.
impl fmt::Display for Load {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.1} on {} cores", self.threads, self.cores)
    }
}
