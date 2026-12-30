//! The ringer's loop: it ticks the ringer on each event and never on a clock's beat. An event is the answer on what is due,
//! which comes once the mailroom appends past the last answer, a turn ends or the store is written, as the owner's hold is; the
//! start of a wake it runs; the end of one it ran or of one an earlier ringer left; and the instant a timed rule sets, such as
//! a failed wake's retry. An answer comes within [`WaitRoute::POLL`] with none of these, so a tick notes the members' live
//! conversations at least that often. Each tick reads the session records and the roster afresh.

use std::{
    collections::BTreeSet,
    io,
    ops::ControlFlow,
    panic::{
        self,
        AssertUnwindSafe,
    },
    sync::{
        Arc,
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock,
    Refusal,
};
use co_messages::{
    envelope::WaitRoute,
    msg::due::{
        DueAsk,
        DueSet,
        TellsDue,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    kernel::Kernel,
    ring::{
        Ringer,
        Wake,
    },
    watcher::Input,
};

/// How long after a tick that failed the timed rules wait.
const REST: SignedDuration = SignedDuration::from_secs(2);

/// What wakes the loop.
#[derive(Debug)]
pub enum Event {
    /// The answer on what is due, or why there is none.
    Due(Result<DueSet, Refusal>),
    /// The kernel's word: a watched process ended.
    Kernel(Input),
    /// The claude of a wake the loop ran runs, its pid saved.
    Launched,
    /// A wake the loop ran ended.
    Ended,
    /// The loop ends.
    Stop,
}

/// The loop: the ringer, the channel every event comes on, and what the last answer said.
pub struct Ringing {
    ringer: Arc<Ringer>,
    clock: Arc<dyn Clock + Send + Sync>,
    kernel: Kernel,
    events: Sender<Event>,
    heard: Receiver<Event>,
    asks: Sender<DueAsk>,
    /// The last answer, which the next ask goes on from.
    last: DueSet,
    /// Whether that stands: nobody is rung or woken while there is none.
    known: bool,
    /// Whether an ask waits for its answer.
    asking: bool,
    /// When to ask again after an ask got no answer.
    retry: Option<Timestamp>,
    /// Until when no timed rule ticks after a tick that failed; an event does.
    rest: Option<Timestamp>,
    /// The processes of earlier wakes whose exit the kernel watches.
    watched: BTreeSet<u32>,
}

/// The loop on a thread of its own. Dropped, it ends once its tick is over, which nobody waits for: a tick may wait for a log
/// that never opens. The wakes that run go on, and the next ringer takes them over.
pub struct Rings(Sender<Event>);

impl Drop for Rings {
    fn drop(&mut self) {
        if self.0.send(Event::Stop).is_err() {
            tracing::debug!("co_watch::ringing: the loop had ended");
        }
    }
}

impl Ringing {
    /// The loop of `ringer`, which asks `due` what is due.
    pub fn start(
        ringer: Arc<Ringer>,
        due: Arc<dyn TellsDue>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> io::Result<Ringing> {
        let (events, heard) = mpsc::channel();
        let (inputs, told) = mpsc::channel();
        let kernel = Kernel::start(inputs)?;
        let forward = events.clone();
        thread::Builder::new()
            .name("co-ring-kernel".into())
            .spawn(move || Self::forward(&told, &forward))?;
        let (asks, asked) = mpsc::channel();
        let answers = events.clone();
        thread::Builder::new()
            .name("co-ring-due".into())
            .spawn(move || Self::ask(&*due, &asked, &answers))?;
        Ok(Ringing {
            ringer,
            clock,
            kernel,
            events,
            heard,
            asks,
            last: DueSet::default(),
            known: false,
            asking: false,
            retry: None,
            rest: None,
            watched: BTreeSet::new(),
        })
    }

    /// Turns on a thread of its own until the answer drops; `held` is let go after its last turn.
    pub fn runs(mut self, held: impl Send + 'static) -> io::Result<Rings> {
        let rings = Rings(self.events.clone());
        thread::Builder::new()
            .name("co ringer".to_owned())
            .spawn(move || {
                while self.turn() {}
                drop(held);
            })?;
        Ok(rings)
    }

    /// One turn: asks again what is due once the last ask was answered, waits for the next event or timed rule, then ticks the
    /// ringer and starts each wake it claimed on a thread of its own. Whether the loop goes on: a panic ends the turn alone.
    pub fn turn(&mut self) -> bool {
        let turned = panic::catch_unwind(AssertUnwindSafe(|| self.turned()));
        turned
            .unwrap_or_else(|_| {
                tracing::error!(
                    "co_watch::ringing: the turn panicked; the next one follows"
                );
                self.rests();
                ControlFlow::Continue(())
            })
            .is_continue()
    }

    fn rests(&mut self) {
        self.rest = self.clock.now().checked_add(REST).ok();
    }

    /// The same, broken off at the word to end.
    fn turned(&mut self) -> ControlFlow<()> {
        let now = self.clock.now();
        // One reading of the timed rules serves the ask's deadline and the wait.
        let timed = self.ringer.next();
        if !self.asking && self.retry.is_none_or(|at| at <= now) {
            let until = [
                timed,
                self.last.opens,
                now.checked_add(WaitRoute::POLL).ok(),
            ]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(now);
            let ask = DueAsk {
                after: self.last.seq,
                served: self.last.served,
                stored: self.last.stored,
                until,
            };
            if self.asks.send(ask).is_ok() {
                (self.asking, self.retry) = (true, None);
            }
        }
        let first = self.next(now, timed);
        // A due error's retry counts from when the wait ended, not from before it.
        let heard = self.clock.now();
        self.hear(first, heard)?;
        // One tick answers every event heard so far: a burst of appends costs one tick.
        while let Ok(event) = self.heard.try_recv() {
            self.hear(Some(event), heard)?;
        }
        let due = self.known.then_some(&self.last);
        let tick = match self.ringer.tick(due) {
            Ok(tick) => {
                self.rest = None;
                tick
            }
            Err(error) => {
                tracing::error!(%error, "co_watch::ringing: the tick did not run");
                self.rests();
                return ControlFlow::Continue(());
            }
        };
        for member in &tick.rung {
            tracing::info!(member = member.as_str(), "co_watch::ringing: rung");
        }
        for wake in tick.wakes {
            self.wake(wake);
        }
        let adopted = self.ringer.adopted();
        self.watched
            .retain(|pid| adopted.iter().any(|(running, _)| running == pid));
        for (pid, _) in adopted {
            if self.watched.insert(pid)
                && let Err(error) = self.kernel.await_exit(pid)
            {
                tracing::warn!(pid, %error, "co_watch::ringing: an earlier wake's exit is heard at the next answer");
            }
        }
        ControlFlow::Continue(())
    }

    /// Takes in one event, or none once a timed rule's instant came. It breaks at the word to end.
    fn hear(&mut self, event: Option<Event>, now: Timestamp) -> ControlFlow<()> {
        match event {
            Some(Event::Due(Ok(set))) => {
                if set.served > self.last.served {
                    self.ringer.serves();
                }
                (self.last, self.known, self.asking) = (set, true, false);
            }
            Some(Event::Due(Err(error))) => {
                tracing::warn!(%error, "co_watch::ringing: what is due is not known; no member is rung or woken until it is");
                (self.known, self.asking) = (false, false);
                self.retry = now.checked_add(WaitRoute::POLL).ok();
            }
            Some(Event::Kernel(Input::Stopped(source))) => {
                tracing::warn!(
                    source,
                    "co_watch::ringing: the kernel's listener stopped; an earlier wake's exit is heard at answers"
                );
            }
            Some(Event::Stop) => return ControlFlow::Break(()),
            Some(Event::Kernel(_) | Event::Launched | Event::Ended) | None => {}
        }
        ControlFlow::Continue(())
    }

    /// The next event, waiting no later than the next timed rule, `timed` or the due retry; none once that instant
    /// comes first.
    fn next(&self, now: Timestamp, timed: Option<Timestamp>) -> Option<Event> {
        let due = [timed, self.retry].into_iter().flatten().min();
        let due = due.map(|due| self.rest.map_or(due, |rest| due.max(rest)));
        let Some(due) = due else {
            return self.heard.recv().ok();
        };
        let wait = Duration::try_from(due.duration_since(now)).unwrap_or_default();
        self.heard.recv_timeout(wait).ok()
    }

    /// Runs `wake` on a thread of its own, whose end the loop hears.
    fn wake(&self, wake: Wake) {
        let (ringer, events, here) =
            (self.ringer.clone(), self.events.clone(), wake.clone());
        let thread =
            thread::Builder::new().name(format!("co-ring-wake {}", wake.member.as_str()));
        if let Err(error) = thread.spawn(move || Self::run_wake(&ringer, &wake, &events))
        {
            tracing::warn!(%error, "co_watch::ringing: no thread for a wake; it runs before the next turn");
            Self::run_wake(&self.ringer, &here, &self.events);
        }
    }

    fn run_wake(ringer: &Ringer, wake: &Wake, events: &Sender<Event>) {
        let unread: Vec<String> = wake.unread.iter().map(ToString::to_string).collect();
        tracing::info!(
            member = wake.member.as_str(),
            claude = %wake.claude,
            cwd = %wake.cwd.display(),
            unread = unread.join(", "),
            "co_watch::ringing: waking"
        );
        // A loop that ended ticks no more: nothing is left to tell.
        let saved = || drop(events.send(Event::Launched));
        match ringer.run(wake, &saved) {
            Ok(ran) => tracing::info!(
                member = wake.member.as_str(),
                ?ran,
                "co_watch::ringing: the wake ended"
            ),
            Err(error) => {
                tracing::warn!(member = wake.member.as_str(), %error, "co_watch::ringing: the wake's end was not saved");
            }
        }
        if events.send(Event::Ended).is_err() {
            tracing::info!(
                member = wake.member.as_str(),
                "co_watch::ringing: the loop ended before the wake"
            );
        }
    }

    /// The asker's thread: each ask it is sent, asked of `due`, its answer sent back.
    fn ask(due: &dyn TellsDue, asked: &Receiver<DueAsk>, answers: &Sender<Event>) {
        for ask in asked {
            let answer = panic::catch_unwind(AssertUnwindSafe(|| due.due(ask)));
            let answer =
                answer.unwrap_or_else(|_| Err(Refusal::new("the look at it panicked")));
            if answers.send(Event::Due(answer)).is_err() {
                return;
            }
        }
    }

    /// The kernel's thread of words, each sent on as an event.
    fn forward(told: &Receiver<Input>, events: &Sender<Event>) {
        for input in told {
            if events.send(Event::Kernel(input)).is_err() {
                return;
            }
        }
    }
}
