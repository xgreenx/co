//! Whose move the requests of a test wait for.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::PullRequestRef;
use co_github::Carried;
use co_store::{
    LastMover,
    Mover,
    Movers,
    board::TellsCarried,
};

/// That no verdict of an earlier commit counts.
pub fn none_carried() -> Box<TellsCarried> {
    Box::new(|| Arc::new(Box::new(Carried::default())))
}

/// One answer for every request, as a test says it.
pub struct FoundLast(Mutex<Option<LastMover>>);

impl FoundLast {
    /// The answer `mover`, of which nothing changed since; that nobody looked yet, without one.
    pub fn of(mover: Option<Mover>) -> FoundLast {
        let found = FoundLast(Mutex::default());
        found.finds(mover);
        found
    }

    /// From now on `mover`, of which nothing changed since.
    pub fn finds(&self, mover: Option<Mover>) {
        self.finds_last(mover.map(|mover| LastMover { mover, old: false }));
    }

    /// From now on `last`.
    pub fn finds_last(&self, last: Option<LastMover>) {
        *self.0.lock().expect("the mover") = last;
    }
}

impl Movers for FoundLast {
    fn mover(&self, _: &PullRequestRef) -> Option<LastMover> {
        self.0.lock().expect("the mover").clone()
    }
}
