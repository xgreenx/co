//! The server of the compiler's cache that the runs here compile in. Each compiler it starts is in the class that the
//! server itself was started in, whoever asks it.

use co_core::At;
#[cfg(target_os = "macos")]
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    System,
};
#[cfg(target_os = "macos")]
use co_sys::{
    LSOF,
    Process,
};
#[cfg(target_os = "macos")]
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

#[cfg(target_os = "macos")]
use crate::tree::DEADLINE;

/// The variable that names its port to `sccache`.
pub(crate) const PORT: &str = "SCCACHE_SERVER_PORT";
/// How many ports are looked at, from the one that the settings name on.
const PORTS: u16 = 8;
/// The program's name in the process table.
#[cfg(target_os = "macos")]
const PROGRAM: &str = "sccache";

/// A process that listens on a port of this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener {
    /// Its pid.
    pub pid: i32,
    /// When it started.
    pub since: Option<At>,
    /// Whether it is a compiler's cache.
    pub cache: bool,
    /// Whether it is in the background class, whose programs macOS keeps on the slow cores.
    pub background: bool,
}

/// A server in the background class that a run passed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowServer {
    /// Its port, which the settings name.
    pub port: u16,
    /// Its pid.
    pub pid: i32,
    /// When it started.
    pub since: Option<At>,
    /// The port that the run took in its place; the same where no other was free.
    pub taken: u16,
}

/// The port of the cache's server for one run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachePort {
    /// The port.
    pub port: u16,
    /// The server that it passes by.
    pub slow: Option<SlowServer>,
}

impl CachePort {
    /// `port`, unless `listens` finds a cache's server in the background class there: then the next one where nobody
    /// listens, so that the run starts a server of its own, or where a cache's server outside that class does.
    pub fn from(port: u16, listens: impl Fn(u16) -> Option<Listener>) -> CachePort {
        let Some(server) =
            listens(port).filter(|server| server.cache && server.background)
        else {
            return CachePort { port, slow: None };
        };
        let fits = |next: &u16| {
            listens(*next).is_none_or(|other| other.cache && !other.background)
        };
        let next = (1..PORTS)
            .filter_map(|more| port.checked_add(more))
            .find(fits);
        let taken = next.unwrap_or(port);
        CachePort {
            port: taken,
            slow: Some(SlowServer {
                port,
                pid: server.pid,
                since: server.since,
                taken,
            }),
        }
    }

    /// The same for a run on this machine now.
    pub fn here(port: u16) -> CachePort {
        CachePort::from(port, Listener::on)
    }
}

impl Listener {
    /// The one on `port` now; none where nobody listens, or where that cannot be told.
    #[cfg(target_os = "macos")]
    fn on(port: u16) -> Option<Listener> {
        let asks = [
            LSOF,
            "-nP",
            "-a",
            &format!("-iTCP:{port}"),
            "-sTCP:LISTEN",
            "-Fp",
        ];
        let asks = Command::new(asks.map(str::to_owned), DEADLINE).env(Env::current());
        let told = match System::default().run(&asks) {
            Ok(told) => told,
            Err(error) => {
                tracing::warn!(port, %error, "co_run::cache::Listener::on: who listens there is not told");
                return None;
            }
        };
        // It exits 1 where nobody listens. A line begins with what it tells: `p` and the pid.
        let told = String::from_utf8_lossy(&told.stdout).into_owned();
        let pid: i32 = told
            .lines()
            .find_map(|line| line.strip_prefix('p')?.parse().ok())?;
        let process = Process(pid);
        let entry = process.entry()?;
        Some(Listener {
            pid,
            since: Timestamp::from_second(entry.since).ok().map(At::from),
            cache: entry.name == PROGRAM,
            background: process.background().unwrap_or_default(),
        })
    }

    /// None: only macOS has the background class.
    #[cfg(not(target_os = "macos"))]
    fn on(_: u16) -> Option<Listener> {
        None
    }
}
