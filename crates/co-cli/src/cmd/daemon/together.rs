//! Work that arrives while other work is done, gathered into the next round.

use std::{
    mem,
    sync::{
        Condvar,
        Mutex,
        mpsc::{
            Sender,
            TryRecvError,
            channel,
        },
    },
};

use co_core::Whole as _;

/// Jobs that are done a round at a time, each round holding whatever arrived during the one before.
#[derive(Debug)]
pub struct Together<J, A> {
    line: Mutex<Line<J, A>>,
    /// Told at the end of each round.
    ended: Condvar,
}

/// The jobs that no round took yet.
#[derive(Debug)]
struct Line<J, A> {
    waiting: Vec<(J, Sender<A>)>,
    /// A round is under way.
    under_way: bool,
}

impl<J, A> Default for Together<J, A> {
    fn default() -> Together<J, A> {
        Together {
            line: Mutex::new(Line {
                waiting: Vec::new(),
                under_way: false,
            }),
            ended: Condvar::new(),
        }
    }
}

/// A round under way; dropped, it is over, and one of those that wait begins the next.
struct Round<'t, J, A>(&'t Together<J, A>);

impl<J, A> Drop for Round<'_, J, A> {
    fn drop(&mut self) {
        self.0.line.lock().whole().under_way = false;
        self.0.ended.notify_all();
    }
}

impl<J, A> Together<J, A> {
    /// The answer to `job`, from a round of this thread's or of another's; none where that round ended without one. `work`
    /// answers the jobs of a round in their order. Whoever has an answer waits for no later round.
    pub fn done(&self, job: J, work: impl FnOnce(Vec<J>) -> Vec<A>) -> Option<A> {
        let (tell, told) = channel();
        let mut line = self.line.lock().whole();
        line.waiting.push((job, tell));
        while line.under_way {
            line = self.ended.wait(line).whole();
            match told.try_recv() {
                Ok(answer) => return Some(answer),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
        }
        line.under_way = true;
        let round = Round(self);
        let taken = mem::take(&mut line.waiting);
        drop(line);
        let (jobs, tellers): (Vec<J>, Vec<Sender<A>>) = taken.into_iter().unzip();
        for (tell, answer) in tellers.iter().zip(work(jobs)) {
            // Its asker waits for this answer or for the round's end.
            let _ = tell.send(answer);
        }
        drop(tellers);
        drop(round);
        told.try_recv().ok()
    }
}
