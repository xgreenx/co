//! Asking GitHub again while it works out whether a pull request merges.

use std::thread;
use std::time::Duration;

/// How often, and how far apart, GitHub is asked again whether a PR merges while it works that out.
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
        reason = "GitHub announces nowhere that it worked out whether a PR merges"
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
