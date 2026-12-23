//! The nightly drill's history: a night that failed, and a morning with no night, are told to the team lead.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use co_core::company::LAUNCHD_PREFIX;
use co_core::{Home, TEAM_LEAD};
use co_messages::messages::record::Wake;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::duty::{Duty, Tell};

/// The hour of the day by which the night's line stands: the drill starts at 04:00 and ends within minutes.
const BY: i8 = 5;
/// How long until the next pass if the calendar cannot say when the next day's hour is.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The drill duty: `build/drill/drill.sh` appends one line a night to its history, each of which brings a pass, and
/// one more pass a day looks for the day's line.
pub struct DrillWatch {
    /// The drill's history.
    pub history: PathBuf,
    /// The zone launchd starts the drill in and its lines' days are of.
    pub zone: TimeZone,
}

/// What the drill duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DrillTold {
    /// How many lines of the history were read; the first pass, with none, reads the last line alone.
    #[serde(default)]
    pub lines: Option<usize>,
    /// The last day told to have no night.
    #[serde(default)]
    pub missed: Option<Date>,
}

/// A line that is no night's.
#[derive(Debug, Error)]
#[error("no night of the drill: {0:?}")]
pub struct NoNight(String);

/// One night, as its line names it:
/// `2026-12-22 co-<build> exit=1 step=daemon wake=none minutes=0 kept=<folder>`.
struct Night {
    day: Date,
    build: String,
    passed: bool,
    step: String,
    /// The folder of a failed night.
    kept: Option<PathBuf>,
}

impl FromStr for Night {
    type Err = NoNight;

    fn from_str(line: &str) -> Result<Night, NoNight> {
        let mut words = line.split(' ');
        let day = words.next().and_then(|day| day.parse().ok());
        let build = words.next().filter(|build| build.starts_with("co-"));
        let field = |name: &str| {
            line.split(' ')
                .find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
        };
        match (day, build, field("exit"), field("step")) {
            (Some(day), Some(build), Some(exit), Some(step)) => Ok(Night {
                day,
                build: build.to_owned(),
                passed: exit == "0",
                step: step.to_owned(),
                kept: field("kept").map(PathBuf::from),
            }),
            _ => Err(NoNight(line.to_owned())),
        }
    }
}

impl Night {
    /// The last line of a failed night's log, or why it does not read.
    fn last(&self) -> String {
        let Some(kept) = &self.kept else {
            return "it kept no folder".to_owned();
        };
        match fs::read_to_string(kept.join("drill.log")) {
            Ok(log) => log.lines().last().unwrap_or("its log is empty").to_owned(),
            Err(error) => format!("its log does not read: {error}"),
        }
    }

    /// The message of a failed night.
    fn failed(&self) -> Tell {
        let mut text = format!(
            "The nightly drill of {} failed at step `{}` on {}:\n{}",
            self.day,
            self.step,
            self.build,
            self.last()
        );
        if let Some(kept) = &self.kept {
            text += &format!("\nThe night's folder: {}", kept.display());
        }
        Tell::notice(TEAM_LEAD, text, Wake::Now)
    }
}

impl DrillWatch {
    /// The drill of the company at `home`, in this machine's zone.
    pub fn of(home: &Home) -> DrillWatch {
        DrillWatch {
            history: home.work().join("drill").join("history.txt"),
            zone: TimeZone::system(),
        }
    }

    /// The history's text; none where no night wrote one.
    fn text(&self) -> io::Result<Option<String>> {
        match fs::read_to_string(&self.history) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => read.map(Some),
        }
    }
}

impl Duty for DrillWatch {
    const NAME: &'static str = "drill";
    type Told = DrillTold;
    type Error = io::Error;

    /// Until the next [`BY`] o'clock.
    fn every(&self, now: Timestamp) -> Duration {
        let now = now.to_zoned(self.zone.clone());
        let days = i64::from(now.hour() >= BY);
        let next = now
            .date()
            .checked_add(days.days())
            .and_then(|day| day.at(BY, 0, 0, 0).to_zoned(self.zone.clone()));
        next.ok()
            .and_then(|next| Duration::try_from(now.duration_until(&next)).ok())
            .unwrap_or(DAY)
    }

    fn follows(&self) -> Vec<PathBuf> {
        match self.history.try_exists() {
            Ok(false) => Vec::new(),
            Ok(true) | Err(_) => vec![self.history.clone()],
        }
    }

    fn pass(&mut self, told: &mut DrillTold, now: Timestamp) -> io::Result<Vec<Tell>> {
        let text = match self.text()? {
            Some(text) => text,
            // A company that never had a history runs no drill; one whose history is gone misses its nights.
            None if told.lines.is_none_or(|read| read == 0) => return Ok(Vec::new()),
            None => String::new(),
        };
        // A line still being written has no newline yet; the write that ends it brings the next pass.
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let lines: Vec<&str> = whole.lines().collect();
        // A history shorter than the one read was started anew.
        let read = told.lines.filter(|&read| read <= lines.len());
        let from = read.unwrap_or(lines.len().saturating_sub(1));
        let night = |line: &&str| {
            line.parse::<Night>()
                .inspect_err(|error| tracing::warn!(%error, "a line of the drill's history is passed over"))
                .ok()
        };
        let mut tells: Vec<Tell> = lines[from..]
            .iter()
            .filter_map(night)
            .filter(|night| !night.passed)
            .map(|night| night.failed())
            .collect();
        told.lines = Some(lines.len());

        let now = now.to_zoned(self.zone.clone());
        let today = now.date();
        let ran = || lines.iter().rev().filter_map(night).any(|night| night.day == today);
        if now.hour() >= BY && told.missed != Some(today) && !ran() {
            let text = format!(
                "The nightly drill of {today} left no line in {} by 0{BY}:00: launchd did not start it, or it did not \
                 end. `launchctl print gui/$(id -u)/{LAUNCHD_PREFIX}.drill` shows its last run.",
                self.history.display()
            );
            tells.push(Tell::notice(TEAM_LEAD, text, Wake::Now));
            told.missed = Some(today);
        }
        Ok(tells)
    }
}
