//! One wait at the daemon for all the pages that wait for a change.

use std::{
    sync::{
        Condvar,
        Mutex,
        MutexGuard,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::Whole as _;

use co_core::daemon::{
    self,
    Daemon,
};
use co_page::follow::{
    Follow,
    FollowRoute,
    Followed,
    Marks,
};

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
    /// Why the last ask that ended brought nothing.
    failed: Option<NoAnswer>,
}

impl State {
    /// The marks, once they are others than the `known` ones.
    fn news(&self, known: Option<Marks>) -> Option<Marks> {
        self.marks.filter(|marks| known != Some(*marks))
    }
}

impl Follower {
    /// Other marks than the `known` ones once there are any, or the same when the daemon's wait ends.
    pub(crate) fn follow(
        &self,
        known: Option<Marks>,
        daemon: &dyn Daemon,
    ) -> Result<Marks, NoAnswer> {
        let mut state = self.lock();
        if let Some(marks) = state.news(known) {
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
                .whole();
            state.pages -= 1;
        } else {
            state.asking = true;
            let (held, moved) = (state.marks, state.moved);
            drop(state);
            Asking::of(self).ask(held, moved, daemon);
            state = self.lock();
        }
        // A page may wake after a later ask has failed: what its own ask brought still counts.
        match (state.news(known), state.failed) {
            (Some(marks), _) => Ok(marks),
            (None, Some(reason)) => Err(reason),
            (None, None) => state.marks.ok_or(NoAnswer::Silent),
        }
    }

    /// The marks as the daemon last gave them.
    pub(crate) fn marks(&self) -> Option<Marks> {
        self.lock().marks
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().whole()
    }
}

/// The ask that one page runs for all. Its end keeps what came of it, frees that page's place and wakes the others,
/// after a panic too.
struct Asking<'f> {
    follower: &'f Follower,
    outcome: Result<Followed, NoAnswer>,
}

impl Asking<'_> {
    /// An ask that has no answer yet.
    fn of(follower: &Follower) -> Asking<'_> {
        Asking {
            follower,
            outcome: Err(NoAnswer::Silent),
        }
    }

    /// Asks the daemon for other marks than the `held` ones, which moved at `moved`.
    #[expect(
        clippy::disallowed_methods,
        reason = "it sets the pace of the asks; it waits for nothing"
    )]
    fn ask(mut self, held: Option<Marks>, moved: Option<Instant>, daemon: &dyn Daemon) {
        if let Some(moved) = moved {
            thread::sleep(PACE.saturating_sub(moved.elapsed()));
        }
        let ask = Follow {
            known: held,
            poll: FollowRoute::POLL,
        };
        let answer = daemon::ask::<FollowRoute>(daemon, &ask, DEADLINE);
        self.outcome = answer.map_err(|unanswered| NoAnswer::from(&unanswered));
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut state = self.follower.lock();
        state.failed = self.outcome.err();
        if let Ok(Followed::Marks(marks)) = self.outcome {
            state.marks = Some(marks);
            state.moved = Some(Instant::now());
        }
        state.asking = false;
        state.pages -= 1;
        state.asks += 1;
        self.follower.ended.notify_all();
    }
}
