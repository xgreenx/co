//! The power duty: tells the manager and a team lead that the Mac runs on its battery, as it runs low, and once it has
//! power again.

use std::fmt::{self, Display, Formatter};
use std::io;
use std::str::FromStr;
use std::time::Duration;

use co_core::{Command, CommandRunner, MANAGER, RunError, TEAM_LEAD};
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, News, Tell};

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
}

/// `pmset -g batt` names no source.
#[derive(Debug, thiserror::Error)]
#[error("pmset names no power source: {0:?}")]
pub struct NoSource(String);

impl FromStr for Charge {
    type Err = NoSource;

    /// Reads what `pmset -g batt` prints: `Now drawing from '<source>'`, then a line for each battery with its percent.
    fn from_str(text: &str) -> Result<Charge, NoSource> {
        let source = text.split('\'').nth(1).ok_or_else(|| NoSource(text.to_owned()))?;
        Ok(Charge {
            battery: source != "AC Power",
            percent: text
                .split_whitespace()
                .find_map(|word| word.strip_suffix("%;")?.parse().ok()),
        })
    }
}

/// How far the battery is down when a message goes out, from the first to the last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// The Mac runs on it.
    Battery,
    /// 30% is left.
    Low,
    /// 10% is left.
    Lower,
}

impl Level {
    /// The level `charge` is at; none with power.
    fn of(charge: Charge) -> Option<Level> {
        charge.battery.then_some(match charge.percent {
            Some(..=10) => Level::Lower,
            Some(..=30) => Level::Low,
            _ => Level::Battery,
        })
    }
}

/// Where the duty reads the Mac's power.
pub trait Supply: Send + 'static {
    /// Why it does not read.
    type Error: std::error::Error;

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
    /// The last level told since the Mac had power.
    #[serde(default)]
    pub level: Option<Level>,
}

impl<S: Supply> Duty for Power<S> {
    const NAME: &'static str = "power";

    type Told = PowerTold;
    type Error = S::Error;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        self.supply.news().map(Some)
    }

    fn pass(&mut self, told: &mut PowerTold, _: Timestamp) -> Result<Vec<Tell>, S::Error> {
        let charge = self.supply.charge()?;
        let text = match Level::of(charge) {
            None if told.level.is_some() => {
                told.level = None;
                format!("**The Mac has power again{charge}.**")
            }
            level if level > told.level => {
                told.level = level;
                format!(
                    "**The Mac runs on its battery{charge}.** It goes off when that is empty: plug it in, or hold builds and test runs."
                )
            }
            _ => return Ok(Vec::new()),
        };
        Ok([MANAGER, TEAM_LEAD]
            .map(|address| Tell::notice(address, &text, Wake::Now))
            .into())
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
