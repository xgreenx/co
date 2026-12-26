//! What the daemon itself costs, its memory and its processor time, against the bars the company sets.

use std::fmt;
use std::io;
use std::process;
use std::time::Duration;

use co_core::{Clock as _, SystemClock};
use co_sys::Process;
use jiff::Timestamp;
use rustix::time::{ClockId, clock_gettime};
use serde::{Deserialize, Serialize};

/// How long a daemon runs, or how long ago it was last judged, before it is judged.
const SETTLED: Duration = Duration::from_secs(600);
/// How many readings of the memory are taken: a single one swings by tens of MB, so the smallest counts.
const READINGS: usize = 3;
/// How long between two of them.
const BETWEEN: Duration = Duration::from_secs(30);
/// How long all of them take.
const READING: Duration = BETWEEN.saturating_mul(READINGS as u32 - 1);
/// What one MB of memory is.
const MB: f64 = 1_048_576.0;

/// The bars of the daemon's cost.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Bars")]
pub struct DaemonCost {
    mb: f64,
    percent: f64,
}

/// The bars as they are written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bars {
    /// Its memory, in MB of 1,048,576 bytes.
    mb: f64,
    /// Its processor time, in percent of one core.
    percent: f64,
}

/// Bars that no daemon could hold.
#[derive(Debug, thiserror::Error)]
#[error("a daemon's bars of {mb} MB and {percent} % of a core: each has to be over 0")]
pub struct NoBars {
    mb: f64,
    percent: f64,
}

impl TryFrom<Bars> for DaemonCost {
    type Error = NoBars;

    fn try_from(Bars { mb, percent }: Bars) -> Result<DaemonCost, NoBars> {
        match [mb, percent].iter().all(|bar| bar.is_finite() && *bar > 0.0) {
            true => Ok(DaemonCost { mb, percent }),
            false => Err(NoBars { mb, percent }),
        }
    }
}

/// What a daemon has cost so far.
pub trait Costs: Send {
    /// When it started.
    fn started(&self) -> io::Result<Timestamp>;
    /// The processor time it has used.
    fn used(&self) -> io::Result<Duration>;
    /// The memory it holds now, in bytes.
    fn memory(&self) -> io::Result<u64>;
    /// The program it runs.
    fn program(&self) -> String;
    /// Waits for `time` to pass between two readings.
    fn wait(&self, time: Duration);
}

/// What this process costs.
pub struct OwnCosts;

impl OwnCosts {
    fn process() -> Process {
        Process(process::id().cast_signed())
    }

    fn read<T>(what: &str, found: Option<T>) -> io::Result<T> {
        found.ok_or_else(|| io::Error::other(format!("the system does not tell this process's {what}")))
    }
}

impl Costs for OwnCosts {
    fn started(&self) -> io::Result<Timestamp> {
        let entry = OwnCosts::read("start", OwnCosts::process().entry())?;
        Timestamp::from_second(entry.since).map_err(io::Error::other)
    }

    fn used(&self) -> io::Result<Duration> {
        Duration::try_from(clock_gettime(ClockId::ProcessCPUTime)).map_err(io::Error::other)
    }

    fn memory(&self) -> io::Result<u64> {
        OwnCosts::read("memory", OwnCosts::process().memory())
    }

    fn program(&self) -> String {
        let file = OwnCosts::process().file();
        let name = file.as_deref().and_then(|file| file.file_name());
        // A program's name holds its whole digest: its first digits tell it from the others.
        name.map_or_else(
            || "of an unknown name".to_owned(),
            |name| name.to_string_lossy().chars().take(15).collect(),
        )
    }

    fn wait(&self, time: Duration) {
        SystemClock.sleep(time);
    }
}

/// How the daemon stood when it was last judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Judged {
    /// When.
    pub(crate) judged: Timestamp,
    /// When that daemon started.
    started: Timestamp,
    /// The processor time it had used, in milliseconds.
    used_ms: u64,
    /// Whether its memory was over its bar, which is told already.
    memory_over: bool,
    /// Whether its processor time was.
    core_over: bool,
}

/// What a look at the daemon's cost came to.
pub(crate) enum Looked {
    /// It is judged: what is to tell, empty for nothing new, and how it stands.
    Judged(String, Judged),
    /// It is judged once so much more time has passed.
    Later(Duration),
}

/// One bar, as it stands and as it was told.
struct Bar {
    over: bool,
    was_over: bool,
    text: String,
}

impl DaemonCost {
    /// Judges the daemon by `costs` at `now`, after `last`. Its processor time counts from there, or from its start where
    /// it started since: a start costs more than the time after it, so what it uses during the readings is then over the
    /// bar too, or the bar holds.
    pub(crate) fn judged(self, costs: &dyn Costs, last: Option<Judged>, now: Timestamp) -> io::Result<Looked> {
        let (started, used) = (costs.started()?, costs.used()?);
        let since = |then: Timestamp| Duration::try_from(now.duration_since(then)).unwrap_or_default();
        let before = last.filter(|last| last.started == started);
        let (span, spent) = match before {
            Some(last) => (
                since(last.judged),
                used.saturating_sub(Duration::from_millis(last.used_ms)),
            ),
            None => (since(started), used),
        };
        if let Some(left) = SETTLED.checked_sub(span).filter(|left| !left.is_zero()) {
            return Ok(Looked::Later(left));
        }
        let mut memory = costs.memory()?;
        for _ in 1..READINGS {
            costs.wait(BETWEEN);
            memory = memory.min(costs.memory()?);
        }
        let mb = memory as f64 / MB;
        let mut core = Share { spent, span };
        if before.is_none() {
            let read = Share {
                spent: costs.used()?.saturating_sub(used),
                span: READING,
            };
            if read.percent() < core.percent() {
                core = read;
            }
        }
        let bars = [
            Bar {
                over: mb > self.mb,
                was_over: last.is_some_and(|last| last.memory_over),
                text: format!("{mb:.0} MB of memory, the bar is {}", self.mb),
            },
            Bar {
                over: core.percent() > self.percent,
                was_over: last.is_some_and(|last| last.core_over),
                text: format!("{core}, the bar is {}", self.percent),
            },
        ];
        let told = |over: bool| -> String {
            let new = bars.iter().filter(|bar| bar.over == over && bar.was_over != over);
            new.map(|bar| bar.text.as_str()).collect::<Vec<_>>().join("; ")
        };
        let said = [("over its bar", told(true)), ("within its bar again", told(false))];
        let said: Vec<String> = said
            .iter()
            .filter(|(_, bars)| !bars.is_empty())
            .map(|(how, bars)| format!("{how}: {bars}"))
            .collect();
        let text = match said.is_empty() {
            true => String::new(),
            false => format!(
                "The co daemon is {}. Program {}, up for {}.",
                said.join(". It is "),
                costs.program(),
                Lasted(since(started))
            ),
        };
        let [memory, core] = bars;
        Ok(Looked::Judged(
            text,
            Judged {
                judged: now,
                started,
                used_ms: u64::try_from(used.as_millis()).unwrap_or(u64::MAX),
                memory_over: memory.over,
                core_over: core.over,
            },
        ))
    }
}

/// How much of a core was used over a time. It reads as `5.0 % of a core over the last 10 h 0 min`.
#[derive(Clone, Copy)]
struct Share {
    spent: Duration,
    span: Duration,
}

impl Share {
    fn percent(self) -> f64 {
        100.0 * self.spent.as_secs_f64() / self.span.as_secs_f64()
    }
}

impl fmt::Display for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:.1} % of a core over the last {}",
            self.percent(),
            Lasted(self.span)
        )
    }
}

/// A length of time in hours and minutes.
struct Lasted(Duration);

impl fmt::Display for Lasted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let minutes = self.0.as_secs() / 60;
        write!(f, "{} h {} min", minutes / 60, minutes % 60)
    }
}
