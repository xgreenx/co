//! The time a deadline leaves.

use std::time::{
    Duration,
    Instant,
};

/// How long until a deadline.
pub trait Deadline {
    /// The time left until it; none once it came.
    fn left(self) -> Option<Duration>;
}

impl Deadline for Instant {
    fn left(self) -> Option<Duration> {
        self.checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
    }
}
