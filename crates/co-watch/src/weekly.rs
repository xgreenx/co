//! The weekly runs: each role whose prompt in `build/roles.toml` names `every` (`tuesday 06:45`, UTC) is told at that
//! time to make its run, once per due time. A run covers the time since the last one told, so the runs leave no gap
//! however long the daemon was down.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Build, ConfigError, Refusal};
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use jiff::civil::{Time, Weekday};
use jiff::fmt::strtime::BrokenDownTime;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::day::UtcDay as _;
use crate::duty::{Duty, Tell};

/// How `every` is written: a weekday's full name in any case, then the time.
const EVERY: &str = "%A %H:%M";
/// How a notice names a due time.
const MINUTE: &str = "%Y-%m-%d %H:%M";
/// The time between two runs of a role.
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Why the weekly runs do not start, or a pass told nothing.
#[derive(Debug, Error)]
pub enum WeeklyError {
    /// `roles.toml` did not read.
    #[error(transparent)]
    Roles(#[from] ConfigError),
    /// An `every` is no weekly time.
    #[error("every `{every}` is no weekday and UTC time, such as `tuesday 06:45`: {source}")]
    Every {
        /// The text.
        every: String,
        /// Why.
        source: jiff::Error,
    },
    /// The roster did not read.
    #[error(transparent)]
    Staff(#[from] Refusal),
    /// The calendar holds no such due time.
    #[error(transparent)]
    Calendar(#[from] jiff::Error),
}

/// A weekly time in UTC, as `monday 06:45`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Every {
    weekday: Weekday,
    at: Time,
}

impl FromStr for Every {
    type Err = WeeklyError;

    fn from_str(text: &str) -> Result<Every, WeeklyError> {
        let read = || {
            let read = BrokenDownTime::parse(EVERY, text)?;
            let weekday = read
                .weekday()
                .ok_or_else(|| jiff::Error::from_args(format_args!("no weekday")))?;
            Ok(Every {
                weekday,
                at: read.to_time()?,
            })
        };
        read().map_err(|source| WeeklyError::Every {
            every: text.to_owned(),
            source,
        })
    }
}

impl Every {
    /// The latest such time at or before `now`.
    pub fn last(&self, now: Timestamp) -> Result<Timestamp, jiff::Error> {
        let today = now.day();
        let day = today.tomorrow()?.nth_weekday(-1, self.weekday)?;
        let due = day.to_datetime(self.at).to_zoned(TimeZone::UTC)?.timestamp();
        if due <= now { Ok(due) } else { due.checked_sub(WEEK) }
    }
}

/// The weekly runs duty: a pass at each role's due time. A role nobody holds stays due, and its next run covers that
/// week too.
pub struct WeeklyRuns {
    schedules: BTreeMap<String, Every>,
    staff: Arc<KeptStaff>,
}

impl WeeklyRuns {
    /// The runs `build`'s roles name, told to the members `staff` holds.
    pub fn of(build: &Build, staff: Arc<KeptStaff>) -> Result<WeeklyRuns, WeeklyError> {
        Ok(WeeklyRuns {
            schedules: WeeklyRuns::schedules(build)?,
            staff,
        })
    }

    /// When each role of `build` that names a weekly run is due.
    pub fn schedules(build: &Build) -> Result<BTreeMap<String, Every>, WeeklyError> {
        let schedules = build.schedules()?.into_iter();
        schedules.map(|(role, every)| Ok((role, every.parse()?))).collect()
    }
}

/// What the weekly runs duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WeeklyTold {
    /// The due time each role was last told of. A role with none is told nothing at its first pass, which records its
    /// last due time: a new schedule starts with its next one.
    #[serde(default)]
    pub due: BTreeMap<String, Timestamp>,
}

impl Duty for WeeklyRuns {
    const NAME: &'static str = "weekly";
    type Told = WeeklyTold;
    type Error = WeeklyError;

    /// Until the next due time of any role.
    fn every(&self, now: Timestamp) -> Duration {
        let left = |every: &Every| {
            let since = Duration::try_from(now.duration_since(every.last(now).ok()?)).ok()?;
            WEEK.checked_sub(since)
        };
        self.schedules.values().filter_map(left).min().unwrap_or(WEEK)
    }

    fn pass(&mut self, told: &mut WeeklyTold, now: Timestamp) -> Result<Vec<Tell>, WeeklyError> {
        let roster = self.staff.read(|_, roster| roster.clone())?;
        let mut tells = Vec::new();
        for (role, every) in &self.schedules {
            let due = every.last(now)?;
            let since = *told.due.entry(role.clone()).or_insert(due);
            let holders: Vec<_> = roster.members().iter().filter(|member| member.role == *role).collect();
            if since >= due || holders.is_empty() {
                continue;
            }
            let text = format!(
                "Weekly run due: cover {} to {} UTC; report to the manager.",
                since.strftime(MINUTE),
                due.strftime(MINUTE)
            );
            tells.extend(
                holders
                    .iter()
                    .map(|member| Tell::notice(&member.session, &text, Wake::Now)),
            );
            told.due.insert(role.clone(), due);
        }
        Ok(tells)
    }
}
