//! What each part of this process costs, counted while it works: what its thread used, asked for and started
//! from the part's begin to its end.

use std::collections::BTreeMap;
use std::mem;
use std::ops::AddAssign;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::Whole as _;
use co_core::daemon::{Caller, Handler, Reply};
use co_sys::{ThisThread, Used};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// The parts since they were last taken.
static METERED: Mutex<BTreeMap<String, Cost>> = Mutex::new(BTreeMap::new());

/// What something cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    /// How often it worked.
    pub turns: u64,
    /// Its own processor time, in microseconds.
    pub own_us: u64,
    /// That of the programs it started, and of theirs.
    pub children_us: u64,
    /// The bytes of the store's files it read, and those that its programs read from a disk.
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

impl From<Used> for Cost {
    /// The cost without its own time and its turns.
    fn from(used: Used) -> Cost {
        Cost {
            children_us: Cost::micros(used.children),
            read: used.bytes + used.children_read,
            programs: used.programs,
            github: used.github,
            ..Cost::default()
        }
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
    name: String,
    turns: u64,
    began: Duration,
    used: Used,
}

impl Part {
    /// `work`, a turn of the part `name`, for what this thread does.
    pub fn of<T>(name: &str, work: impl FnOnce() -> T) -> T {
        Part::counted(name, 1, work)
    }

    fn counted<T>(name: &str, turns: u64, work: impl FnOnce() -> T) -> T {
        let part = Part {
            name: name.to_owned(),
            turns,
            began: ThisThread::used(),
            used: Used::so_far(),
        };
        let done = work();
        drop(part);
        done
    }

    /// The parts since they were last taken; the count begins again.
    pub fn take() -> BTreeMap<String, Cost> {
        mem::take(&mut *METERED.lock().whole())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let cost = Cost {
            turns: self.turns,
            own_us: Cost::micros(ThisThread::used().saturating_sub(self.began)),
            ..Cost::from(Used::so_far() - self.used)
        };
        *METERED.lock().whole().entry(mem::take(&mut self.name)).or_default() += cost;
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
        // It belongs to the turn that gave the answer.
        Part::counted(&format!("route {route}"), 0, || self.0.reached(route, answer));
    }
}
