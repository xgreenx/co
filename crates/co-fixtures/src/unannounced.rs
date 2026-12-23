//! A wait for what no event tells of.

use std::thread;
use std::time::{Duration, Instant};

/// How long a state may take to come: a started program on a busy Mac can need most of it.
const BOUND: Duration = Duration::from_secs(60);
/// How often it is read.
const SAMPLE: Duration = Duration::from_millis(5);

/// A state nothing announces, by its name: a file another process writes, a process that is no child of the test.
#[derive(Clone, Copy, Debug)]
pub struct Unannounced<'a>(pub &'a str);

impl Unannounced<'_> {
    /// Waits until `ready` holds. It fails the test, naming the state, when it does not in time.
    #[track_caller]
    pub fn holds(self, mut ready: impl FnMut() -> bool) {
        self.gives(|| ready().then_some(()));
    }

    /// What `read` gives, once it gives something. It fails the test, naming the state, when it gives nothing in time.
    #[track_caller]
    pub fn gives<T>(self, mut read: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(value) = read() {
                return value;
            }
            assert!(started.elapsed() < BOUND, "waited {BOUND:?} for {}", self.0);
            #[expect(clippy::disallowed_methods, reason = "the one bounded sample")]
            thread::sleep(SAMPLE);
        }
    }
}
