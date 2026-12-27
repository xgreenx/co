//! Which members' wakes run now, told from the session records' processes. A process keeps the environment it
//! started with until it execs, so each process's environment is read once and kept; each look reads only the
//! process table's entry of each recorded process.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    sync::Mutex,
};

use co_core::{
    Pid,
    Sessions,
    Whole as _,
};
use co_sys::{
    Entry,
    Process,
};

use crate::wake::WakeEnv;

/// What the kernel shows of a process: its process table entry, and the environment it started with.
pub trait Processes {
    /// The process table's entry of the process at `pid`; none when none runs there.
    fn entry(&self, pid: i32) -> Option<Entry>;

    /// The environment the process at `pid` started with, while the process there still started at `since`.
    fn env(&self, pid: i32, since: i64) -> Option<BTreeMap<String, String>>;
}

/// The running system's processes.
pub struct Kernel;

impl Processes for Kernel {
    fn entry(&self, pid: i32) -> Option<Entry> {
        Process(pid).entry()
    }

    fn env(&self, pid: i32, since: i64) -> Option<BTreeMap<String, String>> {
        Pid(pid)
            .read()
            .filter(|proc| proc.since == since)
            .and_then(|proc| proc.env)
    }
}

/// One process image: the process at a pid that started at a time, running a program of a name. An exec keeps the pid
/// and the start, and replaces the environment and the name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Image {
    pid: i32,
    entry: Entry,
}

/// The wakes the session records' processes run, each process image's environment read once.
pub struct Wakes<P = Kernel> {
    processes: P,
    /// By process image, the member whose wake it is, or none.
    woken: Mutex<HashMap<Image, Option<String>>>,
}

impl Default for Wakes {
    fn default() -> Wakes {
        Wakes::reading(Kernel)
    }
}

impl<P: Processes> Wakes<P> {
    /// The wakes `processes` shows.
    pub fn reading(processes: P) -> Wakes<P> {
        Wakes {
            processes,
            woken: Mutex::new(HashMap::new()),
        }
    }

    /// Whether a watcher's wake of `member` runs now: a live process of `sessions`' records that started with a wake's
    /// environment for it. The environment of an image read before is not read again, one that did not read is read
    /// at the next look, and no lock is held while one is read.
    pub fn runs(&self, member: &str, sessions: &Sessions) -> bool {
        let live: HashSet<Image> = sessions
            .0
            .iter()
            .filter_map(|record| {
                let pid = record.pid?;
                let entry = self.processes.entry(pid)?;
                (!entry.exited && record.started_at(entry.since))
                    .then_some(Image { pid, entry })
            })
            .collect();
        let unread: Vec<Image> = {
            let woken = self.woken.lock().whole();
            live.iter()
                .filter(|image| !woken.contains_key(image))
                .cloned()
                .collect()
        };
        let read: Vec<(Image, Option<String>)> = unread
            .into_iter()
            .filter_map(|image| {
                let env = self.processes.env(image.pid, image.entry.since)?;
                let woken = WakeEnv::woken(&env).map(str::to_owned);
                Some((image, woken))
            })
            .collect();
        let mut woken = self.woken.lock().whole();
        woken.extend(read);
        woken.retain(|image, _| live.contains(image));
        woken.values().any(|woken| woken.as_deref() == Some(member))
    }
}
