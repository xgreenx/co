//! The ringer's loop, `co msg ring`: it ticks the ringer on each event and never on a clock's beat. An event is
//! `msg.due`'s answer, which the daemon gives once its mailroom appends past the last answer; a change the kernel
//! reports to a file it follows, the staff log, where the owner's hold is appended; the start of a wake it runs; the
//! end of one it ran or of one an earlier ringer left; and the instant a timed rule sets, such as a failed wake's
//! retry. The daemon answers within [`WaitRoute::POLL`] with no append, so a tick notes the members' live
//! conversations at least that often. Each tick reads the session records and the roster afresh.

use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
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
    daemon::{
        self,
        Daemon,
        Unanswered,
    },
};
use co_messages::envelope::{
    Due,
    DueAsk,
    DueRoute,
    DueSet,
    Seq,
    WaitRoute,
};
use jiff::Timestamp;

use crate::{
    kernel::Kernel,
    ring::{
        Ringer,
        Wake,
    },
    watcher::Input,
};

/// How much longer than its `until` a `msg.due` ask waits for the answer: the trip over the socket.
pub const GRACE: Duration = Duration::from_secs(5);

/// What wakes the loop.
#[derive(Debug)]
pub enum Event {
    /// `msg.due`'s answer, or why there is none.
    Due(Result<DueSet, Unanswered>),
    /// The kernel's word: a followed file changed, or a watched process ended.
    Kernel(Input),
    /// The claude of a wake the loop ran runs, its pid saved.
    Launched,
    /// A wake the loop ran ended.
    Ended,
}

/// The loop: the ringer, the channel every event comes on, and what the last `msg.due` answer said.
pub struct Ringing {
    ringer: Arc<Ringer>,
    clock: Arc<dyn Clock + Send + Sync>,
    kernel: Kernel,
    events: Sender<Event>,
    heard: Receiver<Event>,
    asks: Sender<DueAsk>,
    /// The append the last answer was as of.
    after: Seq,
    /// The count of normal turn ends the last answer was as of.
    served: u64,
    /// The last answer's due set; none while the daemon gives none.
    due: Option<Vec<Due>>,
    /// Whether an ask waits for its answer.
    asking: bool,
    /// When the last answer said the next member's quiet window ends, which the next ask waits no longer than.
    opens: Option<Timestamp>,
    /// When to ask again after an ask got no answer.
    retry: Option<Timestamp>,
    /// The processes of earlier wakes whose exit the kernel watches.
    watched: BTreeSet<u32>,
    /// The files whose changes tick the loop.
    follow: Vec<PathBuf>,
    /// Those the kernel does not follow now, each warned of once.
    lost: BTreeSet<PathBuf>,
}

impl Ringing {
    /// The loop of `ringer`, asking `daemon`, ticking again on each change of the files `follow` names.
    pub fn start(
        ringer: Arc<Ringer>,
        daemon: Arc<dyn Daemon + Send + Sync>,
        clock: Arc<dyn Clock + Send + Sync>,
        follow: &[PathBuf],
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
        let asker = clock.clone();
        thread::Builder::new()
            .name("co-ring-due".into())
            .spawn(move || Self::ask(&*daemon, &*asker, &asked, &answers))?;
        let mut ringing = Ringing {
            ringer,
            clock,
            kernel,
            events,
            heard,
            asks,
            after: Seq::default(),
            served: 0,
            due: None,
            asking: false,
            opens: None,
            retry: None,
            watched: BTreeSet::new(),
            follow: follow.to_vec(),
            lost: BTreeSet::new(),
        };
        ringing.follow();
        Ok(ringing)
    }

    /// Turns until the process ends.
    pub fn run(&mut self) -> ! {
        loop {
            self.turn();
        }
    }

    /// One turn: asks `msg.due` again once the last ask was answered, waits for the next event or timed rule, follows
    /// the files again, then ticks the ringer and starts each wake it claimed on a thread of its own.
    pub fn turn(&mut self) {
        let now = self.clock.now();
        // One reading of the timed rules serves the ask's deadline and the wait.
        let timed = self.ringer.next();
        if !self.asking && self.retry.is_none_or(|at| at <= now) {
            let until = [timed, self.opens, now.checked_add(WaitRoute::POLL).ok()]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(now);
            let ask = DueAsk {
                after: self.after,
                served: self.served,
                until,
            };
            if self.asks.send(ask).is_ok() {
                (self.asking, self.retry) = (true, None);
            }
        }
        let first = self.next(now, timed);
        // A due error's retry counts from when the wait ended, not from before it.
        let heard = self.clock.now();
        self.hear(first, heard);
        // One tick answers every event heard so far: a burst of appends costs one tick.
        while let Ok(event) = self.heard.try_recv() {
            self.hear(Some(event), heard);
        }
        // Before the tick reads them: a line appended to a file written anew is read by this tick or heard by the next.
        self.follow();
        let tick = match self.ringer.tick(self.due.as_deref()) {
            Ok(tick) => tick,
            Err(error) => {
                tracing::warn!(%error, "co_watch::ringing: the tick did not run");
                return;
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
    }

    /// Takes in one event, or none once a timed rule's instant came.
    fn hear(&mut self, event: Option<Event>, now: Timestamp) {
        match event {
            Some(Event::Due(Ok(set))) => {
                if set.served > self.served {
                    self.ringer.serves();
                }
                (self.after, self.served) = (set.seq, set.served);
                (self.due, self.asking) = (Some(set.due), false);
                self.opens = set.opens;
            }
            Some(Event::Due(Err(error))) => {
                tracing::warn!(%error, "co_watch::ringing: msg.due got no answer; no member is rung or woken until it does");
                self.due = None;
                self.asking = false;
                self.retry = now.checked_add(WaitRoute::POLL).ok();
            }
            Some(Event::Kernel(Input::Stopped(source))) => {
                tracing::warn!(
                    source,
                    "co_watch::ringing: the kernel's listener stopped; file changes and an earlier wake's exit are heard at answers"
                );
            }
            Some(Event::Kernel(Input::Dropped(path))) => {
                tracing::warn!(
                    path = %path.display(),
                    "co_watch::ringing: a followed file was replaced by one not followed; it is followed again once it is a plain file"
                );
            }
            Some(Event::Kernel(_) | Event::Launched | Event::Ended) | None => {}
        }
    }

    /// Follows each file again: one removed and written anew is a new file, which the kernel follows only once asked,
    /// and one followed already stays one watch. A file that is not there has its folder followed from then on, so its
    /// writing is heard; the folder's other changes, such as the ringer's own saves of `ring.json`, then cost a tick
    /// each, so a folder is followed only once its file is missing.
    fn follow(&mut self) {
        for path in &self.follow {
            let mut followed = self.kernel.follow(path);
            if followed.is_err()
                && let Some(folder) = path.parent()
            {
                if let Err(error) = self.kernel.follow(folder) {
                    tracing::debug!(%error, "co_watch::ringing: a missing file's folder is not followed");
                }
                followed = self.kernel.follow(path);
            }
            match followed {
                Ok(()) => {
                    if self.lost.remove(path) {
                        tracing::info!(path = %path.display(), "co_watch::ringing: followed again");
                    }
                }
                Err(error) => {
                    if self.lost.insert(path.clone()) {
                        tracing::warn!(path = %path.display(), %error, "co_watch::ringing: its changes are heard at other events until it is followed again");
                    }
                }
            }
        }
    }

    /// The next event, waiting no later than the next timed rule, `timed` or the due retry; none once that instant
    /// comes first.
    fn next(&self, now: Timestamp, timed: Option<Timestamp>) -> Option<Event> {
        let due = [timed, self.retry].into_iter().flatten().min();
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

    /// The asker's thread: each ask it is sent, asked of `daemon`, its answer sent back.
    fn ask(
        daemon: &dyn Daemon,
        clock: &dyn Clock,
        asked: &Receiver<DueAsk>,
        answers: &Sender<Event>,
    ) {
        for ask in asked {
            let left = Duration::try_from(ask.until.duration_since(clock.now()))
                .unwrap_or_default()
                .min(WaitRoute::POLL);
            let answer = daemon::ask::<DueRoute>(daemon, &ask, left + GRACE);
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
