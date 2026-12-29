//! How far a program steps back from the others of this machine.

/// Which of this machine's programs another goes behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// Those that somebody waits for.
    Awaited,
}

impl Behind {
    /// The words that start a program so, before its own.
    pub fn words(self) -> &'static [&'static str] {
        match cfg!(target_os = "macos") {
            true => &["/usr/sbin/taskpolicy", "-c", "utility"],
            false => &["nice", "-n", "5"],
        }
    }
}
