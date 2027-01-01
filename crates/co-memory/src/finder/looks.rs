//! The looks that run in the daemon: a few at once, each a program in a process group of its own that ends with its time.

use std::{
    io,
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
        PoisonError,
    },
    thread,
    time::Duration,
};

use co_core::{
    Clock as _,
    CommandRunner as _,
    Home,
    RunError,
    System,
    SystemClock,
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
    Outcome,
    Step,
    Switch,
    Waiting,
};

/// How many run at once on this machine.
const AT_ONCE: usize = 3;
/// The most that one prints, in bytes.
const PRINTS: u64 = 64 * 1024;
/// The most characters of all that it found: more than that would fill a hook's text.
const MOST: usize = 4_000;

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
}

impl LooksAt {
    /// How long a look may run in the company's daemon.
    pub const WITHIN: Duration = Duration::from_secs(30);

    /// Looks for `step`, and keeps what it finds until a hook hands it over.
    fn look(&self, step: &Step) {
        let is_on = || self.switch.is_on(step.member.as_str());
        let ends = |outcome| {
            Logged::of(step, SystemClock.now(), outcome).write(&self.home);
        };
        if !is_on() {
            return ends(Outcome::Off);
        }
        let found = match self.found(step) {
            Ok(found) => found,
            Err(outcome) => return ends(outcome),
        };
        let end = SystemClock.now();
        let logged = Logged {
            memories: found.memories.iter().map(|one| one.id.clone()).collect(),
            dollars: found.dollars,
            ..Logged::of(step, end, Outcome::Nothing)
        };
        if found.memories.is_empty() {
            return logged.write(&self.home);
        }
        // It may have been turned off meanwhile.
        if !is_on() {
            let outcome = Outcome::Off;
            return Logged { outcome, ..logged }.write(&self.home);
        }
        let waiting = Waiting::of(&self.home, &step.conversation);
        if let Err(error) = waiting.keep(step, found, end) {
            tracing::warn!(%error, "co memory: what a look found is not kept");
            let outcome = Outcome::Failed;
            Logged { outcome, ..logged }.write(&self.home);
        }
    }

    /// What the finder's program finds for `step`, or how else it ended. Why it failed goes to the daemon's log without what the
    /// program said, which may quote the conversation.
    fn found(&self, step: &Step) -> Result<Found, Outcome> {
        let command = self
            .finder
            .command(step)
            .ends_within(self.within)
            .guest(PRINTS);
        let done = System::default()
            .run(&command)
            .map_err(|error| match error {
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
        let found = self.finder.found(&done.stdout).map_err(|_| {
            tracing::warn!("co memory: what a look printed does not read");
            Outcome::Failed
        })?;
        let long = found
            .memories
            .iter()
            .map(|one| one.text.encode_utf16().count());
        let long: usize = long.sum();
        if long > MOST {
            tracing::warn!(long, "co memory: a look found more than a hook hands over");
            return Err(Outcome::Failed);
        }
        Ok(found)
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
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next one, once there is one.
    fn next(&self) -> Step {
        let mut waiting = self.lock();
        loop {
            if let Some((_, step)) = waiting.shift_remove_index(0) {
                return step;
            }
            waiting = self
                .rung
                .wait(waiting)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The looks of one daemon, on threads of their own for as long as its process lives.
pub struct Looks {
    at: Arc<LooksAt>,
    steps: Arc<Steps>,
}

impl Looks {
    /// Starts the threads.
    pub fn start(at: LooksAt) -> io::Result<Looks> {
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

    /// Has `step` looked for as soon as there is a place. It takes the place of an older one of its reader that waits still, never
    /// of one that runs.
    pub fn add(&self, step: Step) {
        let reader = (step.conversation.clone(), step.thread.clone());
        let older = self.steps.lock().insert(reader, step);
        self.steps.rung.notify_one();
        if let Some(older) = older {
            Logged::of(&older, SystemClock.now(), Outcome::Replaced).write(&self.at.home);
        }
    }
}
