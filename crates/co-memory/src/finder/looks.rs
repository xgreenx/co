//! The looks that run in the daemon: a few at once, each a program in a process group of its own that ends with its time.

use std::{
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock as _,
    Home,
    RunError,
    System,
    SystemClock,
    Whole as _,
};
use co_session::session::{
    SessionId,
    Thread,
};
use indexmap::IndexMap;

use super::{
    Finder,
    Found,
    Logged,
    LookPrograms,
    NoLook,
    Outcome,
    Remembered,
    Step,
    Switch,
    Waiting,
};

/// How many run at once on this machine.
const AT_ONCE: usize = 3;
/// The most that one prints, in bytes.
const PRINTS: u64 = 64 * 1024;
/// The most characters of all that it hands over: the rest of a hook's text is for what else the hook says.
const MOST: usize = 8_000;
/// How many memories the reader of a review gets at the most.
const FOR_REVIEW: usize = 2;

/// What the looks of one daemon work with.
pub struct LooksAt {
    /// What finds the memories.
    pub finder: Arc<dyn Finder>,
    /// The home that holds what waits and the log.
    pub home: Home,
    /// For whom they are on.
    pub switch: Arc<Switch>,
    /// How long one may run.
    pub within: Duration,
    /// Where the programs that run are noted.
    pub running: LookPrograms,
}

impl LooksAt {
    /// How long a look may run in the company's daemon.
    pub const WITHIN: Duration = Duration::from_secs(30);

    /// What waits for the conversation of `step`.
    fn waiting(&self, step: &Step) -> Waiting {
        Waiting::of(&self.home, &step.conversation)
    }

    /// Holds a place for what the look for `step` will find. Whether there is one: without it nothing is looked for.
    pub fn begin(&self, step: &Step) -> bool {
        let begun = self.waiting(step).begin(step);
        if let Err(error) = &begun {
            tracing::warn!(%error, "co memory: what a look finds would have no place");
            self.end(step, Outcome::Failed);
        }
        begun.is_ok()
    }

    /// Ends the look for `step` by `outcome` with nothing found.
    fn end(&self, step: &Step, outcome: Outcome) {
        self.ends(step, Logged::of(step, SystemClock.now(), outcome));
    }

    /// The same, as `logged` tells.
    fn ends(&self, step: &Step, logged: Logged) {
        if let Err(error) = self.waiting(step).give_up(step) {
            tracing::warn!(%error, "co memory: the place of a look that ended stays");
        }
        logged.write(&self.home);
    }

    /// Looks for `step`, which [`LooksAt::begin`] made a place for, and keeps what it finds until a hook hands it over.
    pub fn look(&self, step: &Step) {
        if !self.is_on(step) {
            return self.end(step, Outcome::Off);
        }
        let waiting = self.waiting(step);
        if !waiting.is_begun(step) {
            return self.end(step, Outcome::Moved);
        }
        let Some((found, logged)) = self.fitting(step) else {
            return;
        };
        let outcome = match waiting.keep(step, found, logged.end) {
            Ok(true) => return,
            Ok(false) => Outcome::Moved,
            Err(error) => {
                tracing::warn!(%error, "co memory: what a look found is not kept");
                Outcome::Failed
            }
        };
        self.ends(step, Logged { outcome, ..logged });
    }

    /// Looks for `step` while its member waits, and gives what it reads; none where nothing fits.
    fn tell(&self, step: &Step) -> Option<Remembered> {
        if !self.is_on(step) {
            self.end(step, Outcome::Off);
            return None;
        }
        let (mut found, logged) = self.fitting(step)?;
        found.memories.truncate(FOR_REVIEW);
        let told = found.told(step, logged.end);
        let logged = Logged {
            outcome: Outcome::Shown,
            memories: told.ids.clone(),
            ..logged
        };
        logged.write(&self.home);
        Some(told)
    }

    fn is_on(&self, step: &Step) -> bool {
        self.switch.is_on(step.who.member.as_str())
    }

    /// What fits `step`, with its line of the log. Where nothing does, or the looks were turned off meanwhile, the look is ended.
    fn fitting(&self, step: &Step) -> Option<(Found, Logged)> {
        let found = panic::catch_unwind(AssertUnwindSafe(|| self.found(step)));
        let found = found.unwrap_or_else(|_| {
            tracing::error!("co memory: a look panicked; the next one follows");
            Err(Outcome::Failed)
        });
        let found = match found {
            Ok(found) => found.within(MOST),
            Err(outcome) => {
                self.end(step, outcome);
                return None;
            }
        };
        let end = SystemClock.now();
        let logged = Logged {
            memories: found.memories.iter().map(|one| one.id.clone()).collect(),
            dollars: found.dollars,
            report: found.report.clone(),
            ..Logged::of(step, end, Outcome::Nothing)
        };
        if found.memories.is_empty() {
            let outcome = match found.report.is_failed() {
                true => Outcome::Failed,
                false => logged.outcome,
            };
            self.ends(step, Logged { outcome, ..logged });
            return None;
        }
        // It may have been turned off meanwhile.
        if !self.is_on(step) {
            let outcome = Outcome::Off;
            self.ends(step, Logged { outcome, ..logged });
            return None;
        }
        Some((found, logged))
    }

    /// What the finder's program finds for `step`, or how else it ended. Why it failed goes to the daemon's log without what the
    /// program said, which may quote the conversation.
    fn found(&self, step: &Step) -> Result<Found, Outcome> {
        let ends = SystemClock.now() + self.within;
        let command = self.finder.command(step, ends).map_err(|error| {
            tracing::warn!(%error, "co memory: a look does not begin");
            match error {
                NoLook::Off => Outcome::Off,
                NoLook::Empty => Outcome::Nothing,
                NoLook::Spent => Outcome::Spent,
                NoLook::Unread(_) => Outcome::Failed,
            }
        })?;
        let command = command.ends_within(self.within).guest(PRINTS);
        let mut runs = None;
        let done = System::default().run_noted(&command, |pid| {
            runs = Some(pid);
            self.running.began(pid);
        });
        if let Some(pid) = runs {
            self.running.ended(pid);
        }
        let done = done.map_err(|error| match error {
            RunError::Timeout { .. } => Outcome::Late,
            RunError::Spawn { source, .. } => {
                tracing::warn!(error = %source, "co memory: a look did not start");
                Outcome::Failed
            }
            _ => Outcome::Failed,
        })?;
        if !done.succeeded() {
            tracing::warn!(code = ?done.code, signal = ?done.signal, "co memory: a look failed");
            return Err(Outcome::Failed);
        }
        self.finder.found(step, &done.stdout).map_err(|_| {
            tracing::warn!("co memory: what a look printed does not read");
            Outcome::Failed
        })
    }
}

/// Whose steps take each other's place.
type Reader = (SessionId, Thread);

/// The steps whose looks have not begun, the oldest reader first.
#[derive(Default)]
struct Steps {
    waiting: Mutex<IndexMap<Reader, Step>>,
    rung: Condvar,
}

impl Steps {
    fn lock(&self) -> MutexGuard<'_, IndexMap<Reader, Step>> {
        self.waiting.lock().whole()
    }

    /// The next one, once there is one.
    fn next(&self) -> Step {
        let mut waiting = self.lock();
        loop {
            if let Some((_, step)) = waiting.shift_remove_index(0) {
                return step;
            }
            waiting = self.rung.wait(waiting).whole();
        }
    }
}

/// The looks of one daemon, on threads of their own for as long as its process lives.
pub struct Looks {
    at: Arc<LooksAt>,
    steps: Arc<Steps>,
}

impl Looks {
    /// Starts the threads, once the programs that a daemon before this one left are ended.
    pub fn start(at: LooksAt) -> io::Result<Looks> {
        at.running.end()?;
        let looks = Looks {
            at: Arc::new(at),
            steps: Arc::default(),
        };
        for _ in 0..AT_ONCE {
            let (at, steps) = (Arc::clone(&looks.at), Arc::clone(&looks.steps));
            thread::Builder::new()
                .name("co memory look".to_owned())
                .spawn(move || {
                    loop {
                        at.look(&steps.next());
                    }
                })?;
        }
        Ok(looks)
    }

    /// Whether a way to find a memory is on now.
    pub fn is_on(&self) -> bool {
        self.at.finder.is_on()
    }

    /// What its member reads of what fits `step`, looked for on the caller's thread; none where nothing fits or no way to find a
    /// memory is on.
    pub fn now(&self, step: &Step) -> Option<Remembered> {
        self.is_on().then(|| self.at.tell(step)).flatten()
    }

    /// Has `step` looked for as soon as there is a place, where a way to find a memory is on. It takes the place of an older one of its reader that waits still, never
    /// of one that runs.
    pub fn add(&self, step: Step) {
        if !self.at.finder.is_on() {
            return;
        }
        self.at.finder.came(&step);
        if !self.at.begin(&step) {
            return;
        }
        let reader = (step.conversation.clone(), step.thread.clone());
        let older = self.steps.lock().insert(reader, step);
        self.steps.rung.notify_one();
        if let Some(older) = older {
            self.at.end(&older, Outcome::Replaced);
        }
    }
}
