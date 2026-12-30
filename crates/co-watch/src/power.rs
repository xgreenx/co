//! The power duty: tells the manager and a team lead that the Mac runs on its battery, as it runs low, and once it has
//! power again.

use std::{
    error::Error,
    fmt::{
        self,
        Display,
        Formatter,
    },
    io,
    str::FromStr,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    RunError,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    News,
    Tell,
};

/// How long after a pass the next one looks where no news brings it sooner.
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// How long `pmset` has to answer.
const DEADLINE: Duration = Duration::from_secs(30);

/// What the Mac draws on, and what its battery holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Charge {
    /// Whether it runs on a battery, its own or a UPS's.
    pub battery: bool,
    /// The battery's percent; none on a Mac without one.
    pub percent: Option<u8>,
    /// How many minutes until it is empty, or full while it charges; none while macOS has no estimate.
    pub minutes: Option<u32>,
}

/// `pmset -g batt` names no source.
#[derive(Debug, thiserror::Error)]
#[error("pmset names no power source: {0:?}")]
pub struct NoSource(String);

impl FromStr for Charge {
    type Err = NoSource;

    /// Reads what `pmset -g batt` prints: `Now drawing from '<source>'`, then a line for each battery with its percent
    /// and its `<hours>:<minutes> remaining`.
    fn from_str(text: &str) -> Result<Charge, NoSource> {
        let source = text
            .split('\'')
            .nth(1)
            .ok_or_else(|| NoSource(text.to_owned()))?;
        let remaining = text.split_once(" remaining").and_then(|(before, _)| {
            let (hours, minutes) =
                before.split_whitespace().next_back()?.split_once(':')?;
            Some(hours.parse::<u32>().ok()? * 60 + minutes.parse::<u32>().ok()?)
        });
        Ok(Charge {
            battery: source != "AC Power",
            percent: text
                .split_whitespace()
                .find_map(|word| word.strip_suffix("%;")?.parse().ok()),
            minutes: remaining,
        })
    }
}

/// How far the battery is down when a message goes out, from the first to the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// The Mac runs on it.
    Battery,
    /// 50% is left.
    Half,
    /// 30% is left.
    Low,
    /// 10% is left.
    Lower,
}

/// The time since which the Mac runs on its battery, and what the battery holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outage {
    /// When a pass first found it without power, which tells one outage from the next.
    pub since: Timestamp,
    /// The lowest percent read since; none for a battery that gives none.
    pub percent: Option<u8>,
    /// How many minutes it lasts by the last reading; none while macOS has no estimate.
    pub minutes: Option<u32>,
}

impl Outage {
    /// The outage `charge` shows at `now`, `before` the one that stood; none with power.
    fn of(charge: Charge, before: Option<Outage>, now: Timestamp) -> Option<Outage> {
        charge.battery.then(|| Outage {
            since: before.map_or(now, |outage| outage.since),
            percent: before
                .and_then(|outage| outage.percent)
                .into_iter()
                .chain(charge.percent)
                .min(),
            minutes: charge.minutes,
        })
    }

    /// The level it is at.
    fn level(self) -> Level {
        match self.percent {
            Some(..=10) => Level::Lower,
            Some(..=30) => Level::Low,
            Some(..=50) => Level::Half,
            _ => Level::Battery,
        }
    }
}

/// What is left, as a sentence.
impl Display for Outage {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.percent {
            Some(percent) => write!(f, "{percent}% is left")?,
            None => write!(f, "What is left is not known")?,
        }
        match self.minutes {
            Some(minutes) => write!(f, ", about {}:{:02} h.", minutes / 60, minutes % 60),
            None => write!(f, "."),
        }
    }
}

/// Where the duty reads the Mac's power.
pub trait Supply: Send + 'static {
    /// Why it does not read.
    type Error: Error;

    /// The power now.
    fn charge(&self) -> Result<Charge, Self::Error>;

    /// What tells of each change of it.
    fn news(&self) -> io::Result<Box<dyn News>>;
}

/// The system's own power, as `pmset` prints it.
pub struct Pmset<R> {
    /// What runs `pmset`.
    pub runner: R,
}

/// Why `pmset` gave no power.
#[derive(Debug, thiserror::Error)]
pub enum PmsetError {
    /// It did not run to its end.
    #[error(transparent)]
    Run(#[from] RunError),
    /// Its answer does not read.
    #[error(transparent)]
    Read(#[from] NoSource),
}

impl<R: CommandRunner + Send + 'static> Supply for Pmset<R> {
    type Error = PmsetError;

    fn charge(&self) -> Result<Charge, PmsetError> {
        let argv = ["/usr/bin/pmset", "-g", "batt"].map(String::from);
        let done = self.runner.run(&Command::new(argv, DEADLINE))?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).parse()?)
    }

    /// `kIOPSNotifyTimeRemaining`, which macOS posts at a change of the source or of a battery's remaining time.
    #[cfg(target_os = "macos")]
    fn news(&self) -> io::Result<Box<dyn News>> {
        Ok(Box::new(co_sys::Notifications::of(
            c"com.apple.system.powersources.timeremaining",
        )?))
    }

    /// Only macOS posts it.
    #[cfg(not(target_os = "macos"))]
    fn news(&self) -> io::Result<Box<dyn News>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// The power duty over `supply`.
pub struct Power<S> {
    /// Where it reads the power.
    pub supply: S,
}

/// What the power duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerTold {
    /// The outage that stands; none with power.
    #[serde(default)]
    pub outage: Option<Outage>,
}

impl<S: Supply> Duty for Power<S> {
    const NAME: &'static str = "power";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = PowerTold;
    type Error = S::Error;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        self.supply.news().map(Some)
    }

    fn pass(
        &mut self,
        told: &mut PowerTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, S::Error> {
        let charge = self.supply.charge()?;
        let before = told.outage;
        told.outage = Outage::of(charge, before, now);
        let text = match (before.map(Outage::level), told.outage.map(Outage::level)) {
            (Some(_), None) => format!("**The Mac has power again{charge}.**"),
            (before, level) if level > before => format!(
                "**The Mac runs on its battery{charge}.** It goes off when that is empty: plug it in, or hold builds and test runs."
            ),
            _ => return Ok(Vec::new()),
        };
        Ok(Tell::leads(&text).into())
    }
}

/// What the battery holds, as a message goes on with it.
impl Display for Charge {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.percent {
            Some(percent) => write!(f, ", {percent}% left"),
            None => Ok(()),
        }
    }
}
