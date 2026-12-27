//! Asking GitHub again for what it doesn't tell yet.

use std::{
    thread,
    time::Duration,
};

/// How often, and how far apart, GitHub is asked again: whether a pull request merges, while it works that out, or for a
/// run it has just made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskAgain {
    /// The most asks after the first.
    pub times: u32,
    /// The wait before each.
    pub apart: Duration,
}

impl Default for AskAgain {
    /// Fifteen seconds in all.
    fn default() -> AskAgain {
        AskAgain {
            times: 5,
            apart: Duration::from_secs(3),
        }
    }
}

impl AskAgain {
    /// Waits and asks until `known`, or the last ask is spent.
    #[expect(
        clippy::disallowed_methods,
        reason = "GitHub announces nowhere that it worked out whether a PR merges, or that a new run can be read"
    )]
    pub fn until(self, mut known: impl FnMut() -> bool) {
        for _ in 0..self.times {
            thread::sleep(self.apart);
            if known() {
                return;
            }
        }
    }
}
