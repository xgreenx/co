//! One wait at the daemon for all the pages that wait for a change.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use co_core::daemon::{self, Daemon};
use co_page::follow::{Follow, FollowRoute, Followed, Marks};

use crate::question::NoAnswer;

/// The most pages that wait at once. A page that is gone keeps its place until the wait ends.
pub const PAGES: usize = 8;
/// Changes that come closer together than this reach the pages as one.
const PACE: Duration = Duration::from_secs(2);
/// How long the daemon has for its answer: its own wait, and what a slow start takes.
const DEADLINE: Duration = FollowRoute::POLL.saturating_add(Duration::from_secs(10));

/// The marks as the daemon last gave them, and the pages that wait for others.
#[derive(Default)]
pub(crate) struct Follower {
    state: Mutex<State>,
    ended: Condvar,
}

#[derive(Default)]
struct State {
    marks: Option<Marks>,
    /// When the marks last moved.
    moved: Option<Instant>,
    pages: usize,
    /// Whether one of the pages asks the daemon for all.
    asking: bool,
    /// How many asks have ended.
    asks: u64,
    /// Why the last ask brought nothing.
    failed: Option<NoAnswer>,
}

impl Follower {
    /// Other marks than the `known` ones once there are any, or the same when the daemon's wait ends.
    pub(crate) fn follow(&self, known: Option<Marks>, daemon: &dyn Daemon) -> Result<Marks, NoAnswer> {
        let mut state = self.lock();
        if let Some(marks) = state.marks.filter(|marks| known != Some(*marks)) {
            return Ok(marks);
        }
        if state.pages >= PAGES {
            return Err(NoAnswer::Full);
        }
        state.pages += 1;
        if state.asking {
            let joined = state.asks;
            state = self
                .ended
                .wait_while(state, |state| state.asks == joined)
                .unwrap_or_else(PoisonError::into_inner);
        } else {
            state.asking = true;
            state.failed = Some(NoAnswer::Silent);
            drop(state);
            let asking = Asking(self);
            self.ask(daemon);
            drop(asking);
            state = self.lock();
        }
        state.pages -= 1;
        match state.failed {
            Some(reason) => Err(reason),
            None => state.marks.ok_or(NoAnswer::Silent),
        }
    }

    /// Asks the daemon once for all the pages, and keeps what came of it.
    #[expect(
        clippy::disallowed_methods,
        reason = "it sets the pace of the asks; it waits for nothing"
    )]
    fn ask(&self, daemon: &dyn Daemon) {
        let (known, moved) = {
            let state = self.lock();
            (state.marks, state.moved)
        };
        if let Some(moved) = moved {
            thread::sleep(PACE.saturating_sub(moved.elapsed()));
        }
        let poll = FollowRoute::POLL;
        let answer = daemon::ask::<FollowRoute>(daemon, &Follow { known, poll }, DEADLINE);
        let mut state = self.lock();
        state.failed = answer.as_ref().err().map(NoAnswer::from);
        if let Ok(Followed::Marks(marks)) = answer {
            state.marks = Some(marks);
            state.moved = Some(Instant::now());
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The ask that runs for all the pages. Its end wakes them, however it ends.
struct Asking<'f>(&'f Follower);

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.asking = false;
        state.asks += 1;
        self.0.ended.notify_all();
    }
}
