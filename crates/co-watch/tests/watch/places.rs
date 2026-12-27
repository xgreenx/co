//! A run of the queue that a test ends.

use std::fs::File;

use co_run::{
    Place,
    Runs,
};

/// Ends runs whose processes are the test itself.
pub(crate) trait Leaves {
    /// Lets `place` go, and waits until nobody holds its lock: a child that another test's thread starts meanwhile has it
    /// until its program runs.
    fn leaves(&self, place: Place);
}

impl Leaves for Runs {
    fn leaves(&self, place: Place) {
        let path = self.log(place.id()).with_extension("lock");
        drop(place);
        let lock = File::open(path).expect("a lock");
        lock.lock_shared().expect("its last holder lets it go");
    }
}
