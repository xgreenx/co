//! Work that arrives while other work is done, gathered into the next round.

use std::sync::{
    Mutex,
    mpsc::{
        Sender,
        channel,
    },
};

use co_core::Whole as _;

/// Jobs that are done a round at a time, each round holding whatever arrived during the one before.
#[derive(Debug)]
pub struct Together<J, A> {
    waiting: Mutex<Vec<(J, Sender<A>)>>,
    /// Held by whoever does a round.
    round: Mutex<()>,
}

impl<J, A> Default for Together<J, A> {
    fn default() -> Together<J, A> {
        Together {
            waiting: Mutex::default(),
            round: Mutex::default(),
        }
    }
}

impl<J, A> Together<J, A> {
    /// The answer to `job`, from a round of this thread's or of another's; none where that round ended without one. `work`
    /// answers the jobs of a round in their order.
    pub fn done(&self, job: J, work: impl FnOnce(Vec<J>) -> Vec<A>) -> Option<A> {
        let (tell, told) = channel();
        self.waiting.lock().whole().push((job, tell));
        let round = self.round.lock().whole();
        // A round before this one may have taken the job along.
        let (jobs, tellers): (Vec<J>, Vec<Sender<A>>) =
            std::mem::take(&mut *self.waiting.lock().whole())
                .into_iter()
                .unzip();
        if !jobs.is_empty() {
            for (tell, answer) in tellers.iter().zip(work(jobs)) {
                // Its asker waits for this answer or for the round.
                let _ = tell.send(answer);
            }
        }
        drop(round);
        told.try_recv().ok()
    }
}
