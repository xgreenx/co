//! What the daemon itself costs, its memory and its processor time, against the bars the company sets.

use std::{
    fmt,
    io,
    process,
    time::Duration,
};

use co_core::{
    Clock as _,
    Home,
    SystemClock,
    daemon::StoreId,
};
use co_sys::Process;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
    de::IgnoredAny,
};

use crate::costs::Stretches;

/// How long a daemon runs before it is judged.
const SETTLED: Duration = Duration::from_secs(600);
/// How many readings of the memory are taken: a single one swings by tens of MB, so the smallest counts.
const READINGS: usize = 3;
/// How long between two of them.
const BETWEEN: Duration = Duration::from_secs(30);
/// How many commands the work is judged by at least: over fewer, what the daemon does by the clock weighs most.
const ENOUGH: usize = 1000;
/// What one MB of memory is.
const MB: f64 = 1_048_576.0;

/// The bars of the daemon's cost.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Bars")]
pub struct DaemonCost {
    mb: f64,
    thousand_commands: Option<Duration>,
}

/// The bars as they are written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bars {
    /// Its memory, in MB of 1,048,576 bytes.
    mb: f64,
    /// Its processor time for each thousand commands, such as `25s`.
    thousand_commands: Option<SignedDuration>,
    /// The bar of an earlier version, in percent of a core: it rose with each member, so nothing is judged by it.
    percent: Option<IgnoredAny>,
}

/// Bars that no daemon could hold.
#[derive(Debug, thiserror::Error)]
pub enum NoBars {
    /// The bar of the memory.
    #[error("a daemon's bar of {0} MB has to be over 0")]
    Memory(f64),
    /// No bar of the work.
    #[error(
        "a daemon's bar of `thousand_commands`, as \"25s\", has to be there and over 0"
    )]
    Work,
}

impl TryFrom<Bars> for DaemonCost {
    type Error = NoBars;

    fn try_from(bars: Bars) -> Result<DaemonCost, NoBars> {
        let Bars {
            mb,
            thousand_commands,
            percent,
        } = bars;
        if !mb.is_finite() || mb <= 0.0 {
            return Err(NoBars::Memory(mb));
        }
        let thousand_commands = match (thousand_commands, percent) {
            (Some(bar), _) if bar.is_positive() => Some(bar.unsigned_abs()),
            (None, Some(_)) => None,
            _ => return Err(NoBars::Work),
        };
        Ok(DaemonCost {
            mb,
            thousand_commands,
        })
    }
}

/// What a daemon has cost so far.
pub trait Costs: Send {
    /// When it started.
    fn started(&self) -> io::Result<Timestamp>;
    /// What it worked in the stretches that began since `since`.
    fn worked(&self, since: Timestamp) -> io::Result<Worked>;
    /// The memory it holds now, in bytes.
    fn memory(&self) -> io::Result<u64>;
    /// The program it runs.
    fn program(&self) -> String;
    /// Waits for `time` to pass between two readings.
    fn wait(&self, time: Duration);
}

/// What a daemon worked over some stretches, and for how many commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Worked {
    /// Its own processor time.
    pub own: Duration,
    /// The commands that ran meanwhile.
    pub commands: usize,
}

impl Worked {
    /// Its processor time for each thousand commands. What it does for the members rises with their commands, so this
    /// stays the same as they grow more.
    fn each_thousand(&self) -> Duration {
        self.own.mul_f64(1000.0 / self.commands.max(1) as f64)
    }
}

/// What this process costs.
pub struct OwnCosts {
    /// The stretches it writes down.
    stretches: Stretches,
}

impl OwnCosts {
    /// Those of the daemon that keeps the stretches of the company `id` under `home`.
    pub fn of(home: &Home, id: &StoreId) -> OwnCosts {
        OwnCosts {
            stretches: Stretches::of(home, id),
        }
    }

    fn process() -> Process {
        Process(process::id().cast_signed())
    }

    fn read<T>(what: &str, found: Option<T>) -> io::Result<T> {
        found.ok_or_else(|| {
            io::Error::other(format!("the system does not tell this process's {what}"))
        })
    }
}

impl Costs for OwnCosts {
    fn started(&self) -> io::Result<Timestamp> {
        let entry = OwnCosts::read("start", OwnCosts::process().entry())?;
        Timestamp::from_second(entry.since).map_err(io::Error::other)
    }

    fn worked(&self, since: Timestamp) -> io::Result<Worked> {
        self.stretches.since(since).map_err(io::Error::other)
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
    /// Since when its work counts: too little of it was not judged yet. None in the record of an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counted: Option<Timestamp>,
    /// When that daemon started. An earlier version reads no record without it.
    started: Timestamp,
    /// What an earlier version counts on from while that daemon runs, and it needs it to read the record: always 0 here,
    /// since the daemon of that version is another.
    used_ms: u64,
    /// Whether its memory was over its bar, which is told already.
    memory_over: bool,
    /// Whether its processor time was.
    core_over: bool,
    /// The bar its memory was judged by, in bytes. None in the record of an earlier version, as for the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory_bar: Option<u64>,
    /// The bar its processor time was judged by, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    core_bar_ms: Option<u64>,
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
    /// Whether it was another one when it was told.
    changed: bool,
    text: String,
}

impl Bar {
    /// Whether nobody was told yet how it stands.
    fn is_news(&self) -> bool {
        self.over != self.was_over || (self.over && self.changed)
    }
}

impl DaemonCost {
    /// Judges the daemon by `costs` at `now`, after `last`: its memory, and its work in the stretches that began since
    /// that was judged, or since its start. Too few commands since then leave the bar of its work as it was, and count at
    /// the next look too. One that is over a bar which changed since is told again.
    pub(crate) fn judged(
        self,
        costs: &dyn Costs,
        last: Option<Judged>,
        now: Timestamp,
    ) -> io::Result<Looked> {
        let started = costs.started()?;
        let up = Duration::try_from(now.duration_since(started)).unwrap_or_default();
        if let Some(left) = SETTLED.checked_sub(up).filter(|left| !left.is_zero()) {
            return Ok(Looked::Later(left));
        }
        let mut memory = costs.memory()?;
        for _ in 1..READINGS {
            costs.wait(BETWEEN);
            memory = memory.min(costs.memory()?);
        }
        let mb = memory as f64 / MB;
        let memory_bar = Some((self.mb * MB) as u64);
        let mut bars = vec![Bar {
            over: mb > self.mb,
            was_over: last.is_some_and(|last| last.memory_over),
            changed: last.is_some_and(|last| last.memory_bar != memory_bar),
            text: format!("{mb:.0} MB of memory, the bar is {}", self.mb),
        }];
        let mut core_over = last.is_some_and(|last| last.core_over);
        let mut core_bar_ms = last.and_then(|last| last.core_bar_ms);
        let mut counted = now;
        if let Some(bar) = self.thousand_commands {
            let since = last.map_or(started, |last| last.counted.unwrap_or(last.judged));
            let worked = costs.worked(since)?;
            if worked.commands < ENOUGH {
                counted = since;
            } else {
                let over = worked.each_thousand() > bar;
                let bar_ms = u64::try_from(bar.as_millis()).ok();
                bars.push(Bar {
                    over,
                    was_over: core_over,
                    changed: core_bar_ms != bar_ms,
                    text: format!("{worked}, the bar is {} s", bar.as_secs_f64()),
                });
                (core_over, core_bar_ms) = (over, bar_ms);
            }
        }
        let told = |over: bool| -> String {
            let new = bars.iter().filter(|bar| bar.over == over && bar.is_news());
            new.map(|bar| bar.text.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        };
        let said = [
            ("over its bar", told(true)),
            ("within its bar again", told(false)),
        ];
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
                Lasted(up)
            ),
        };
        Ok(Looked::Judged(
            text,
            Judged {
                judged: now,
                counted: Some(counted),
                started,
                used_ms: 0,
                memory_over: mb > self.mb,
                core_over,
                memory_bar,
                core_bar_ms,
            },
        ))
    }
}

impl fmt::Display for Worked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let each = self.each_thousand().as_secs_f64();
        write!(
            f,
            "{each:.1} s of processor time for each thousand of {} commands",
            self.commands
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
