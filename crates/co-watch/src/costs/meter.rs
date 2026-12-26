//! What each part of this process costs, counted while it works: a part's own processor time on its thread, and each
//! program it started, as the runner tells of its end.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem;
use std::ops::AddAssign;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::Whole as _;
use co_core::daemon::{Caller, Handler, Reply};
use co_sys::{Process, ThisThread};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// The part of what starts a program outside every part.
const ELSEWHERE: &str = "elsewhere";
/// The program that each call of GitHub starts.
const GITHUB: &str = "gh";

/// The parts since they were last taken.
static METERED: Mutex<BTreeMap<String, Cost>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// The part this thread works for.
    static PART: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// What something cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    /// How often it worked.
    pub turns: u64,
    /// Its own processor time, in microseconds.
    pub own_us: u64,
    /// That of the programs it started, and of theirs.
    pub children_us: u64,
    /// The bytes read from a disk; of a part, those its programs read.
    pub read: u64,
    /// The programs it started.
    pub programs: u64,
    /// Those of them that asked GitHub.
    pub github: u64,
}

impl Cost {
    /// `time` as the costs hold it.
    pub(crate) fn micros(time: Duration) -> u64 {
        u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
    }

    /// All its processor time, in microseconds.
    pub fn core_us(&self) -> u64 {
        self.own_us + self.children_us
    }
}

impl AddAssign for Cost {
    fn add_assign(&mut self, other: Cost) {
        self.turns += other.turns;
        self.own_us += other.own_us;
        self.children_us += other.children_us;
        self.read += other.read;
        self.programs += other.programs;
        self.github += other.github;
    }
}

/// A part at work on this thread. Dropped, by a panic too, it is counted.
pub struct Part {
    began: Duration,
}

impl Part {
    /// `work`, counted for the part `name`; work inside another part counts for that one.
    pub fn of<T>(name: &str, work: impl FnOnce() -> T) -> T {
        if PART.with_borrow(Option::is_some) {
            return work();
        }
        PART.set(Some(name.to_owned()));
        let part = Part {
            began: ThisThread::used(),
        };
        let done = work();
        drop(part);
        done
    }

    /// Counts the `program` that ended at `pid` for the part whose thread waits for it.
    pub fn ended(program: &str, pid: u32) {
        let spent = Process(pid.cast_signed()).spent().unwrap_or_default();
        let github = Path::new(program).file_name().is_some_and(|name| name == GITHUB);
        let cost = Cost {
            children_us: Cost::micros(spent.own + spent.children),
            read: spent.read,
            programs: 1,
            github: u64::from(github),
            ..Cost::default()
        };
        let part = PART.with_borrow(|part| part.as_deref().unwrap_or(ELSEWHERE).to_owned());
        Part::note(part, cost);
    }

    /// The parts since they were last taken; the count begins again.
    pub fn take() -> BTreeMap<String, Cost> {
        mem::take(&mut *METERED.lock().whole())
    }

    fn note(part: String, cost: Cost) {
        *METERED.lock().whole().entry(part).or_default() += cost;
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let cost = Cost {
            turns: 1,
            own_us: Cost::micros(ThisThread::used().saturating_sub(self.began)),
            ..Cost::default()
        };
        if let Some(part) = PART.take() {
            Part::note(part, cost);
        }
    }
}

/// A handler each of whose routes is a part.
pub struct Metered(pub Arc<dyn Handler>);

impl Handler for Metered {
    fn routes(&self) -> &'static [&'static str] {
        self.0.routes()
    }

    fn handle(&self, caller: &Caller, route: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        Part::of(&format!("route {route}"), || self.0.handle(caller, route, ask))
    }

    fn reached(&self, route: &str, answer: &RawValue) {
        Part::of(&format!("route {route}"), || self.0.reached(route, answer));
    }
}
