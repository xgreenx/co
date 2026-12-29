//! How far a program steps back from the others of this machine.

/// Which of this machine's programs another goes behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// Those that somebody waits for.
    Awaited,
    /// All: on macOS it gets the slow cores and the disk's leisure alone.
    All,
}

impl Behind {
    /// The words that start a program so, before its own.
    pub fn words(self) -> &'static [&'static str] {
        match (self, cfg!(target_os = "macos")) {
            (Behind::Awaited, true) => &["/usr/sbin/taskpolicy", "-c", "utility"],
            (Behind::Awaited, false) => &["nice", "-n", "5"],
            (Behind::All, true) => &["/usr/sbin/taskpolicy", "-b"],
            (Behind::All, false) => &["nice", "-n", "19"],
        }
    }
}
