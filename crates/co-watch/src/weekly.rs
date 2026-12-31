//! The weekly runs: each role whose prompt in `build/roles.toml` names `every` (`tuesday 06:45`, UTC) is told at that
//! time to make its run, once per due time. A run covers the time since the last one told, so the runs leave no gap
//! however long the daemon was down.

use std::{
    collections::BTreeMap,
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Body,
    Build,
    ConfigError,
    MANAGER,
    Minute,
    OneLine as _,
    Refusal,
    TakeSaid,
    Taken,
};
use co_ledger::times::Times;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use co_run::Runs;
use co_store::{
    called::called,
    stamp::UtcDay as _,
    store::ReadStore,
    task::Tasks as _,
};
use jiff::{
    Timestamp,
    civil::{
        Time,
        Weekday,
    },
    fmt::strtime::BrokenDownTime,
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    duty::{
        Duty,
        PassError,
        Tell,
    },
    rowtimes::RowTimes,
};

/// How `every` is written: a weekday's full name in any case, then the time.
const EVERY: &str = "%A %H:%M";
/// The most answers of takes that a run's message quotes.
const QUOTED: usize = 20;
/// The time between two runs of a role.
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Why the weekly runs do not start, or a pass told nothing.
#[derive(Debug, Error)]
pub enum WeeklyError {
    /// `roles.toml` did not read.
    #[error(transparent)]
    Roles(#[from] ConfigError),
    /// An `every` is no weekly time.
    #[error(
        "every `{every}` is no weekday and UTC time, such as `tuesday 06:45`: {source}"
    )]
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
        let today = now.utc_day();
        let day = today.tomorrow()?.nth_weekday(-1, self.weekday)?;
        let due = day
            .to_datetime(self.at)
            .to_zoned(TimeZone::UTC)?
            .timestamp();
        if due <= now {
            Ok(due)
        } else {
            due.checked_sub(WEEK)
        }
    }
}

/// The weekly runs duty: a pass at each role's due time. A role nobody holds stays due, and its next run covers that
/// week too.
pub struct WeeklyRuns {
    schedules: BTreeMap<String, Every>,
    staff: Arc<KeptStaff>,
    /// The tasks, whose takes and ended rows a run's message counts.
    store: Arc<ReadStore>,
    /// The queue, for how long a row's runs waited.
    runs: Runs,
    /// The settings, whose table of times is read at each run.
    build: Build,
}

impl WeeklyRuns {
    /// The runs of `schedules`, told to the members `staff` holds, with the takes and the times of `store`'s rows by the
    /// table in `build`, whose runs waited in `runs`.
    pub fn of(
        schedules: BTreeMap<String, Every>,
        build: Build,
        staff: Arc<KeptStaff>,
        store: Arc<ReadStore>,
        runs: Runs,
    ) -> WeeklyRuns {
        WeeklyRuns {
            schedules,
            staff,
            store,
            runs,
            build,
        }
    }

    /// The rows that ended from `since` until `due`, as a paragraph too.
    fn times(&self, since: Timestamp, due: Timestamp) -> String {
        let times = || -> Result<RowTimes, PassError> {
            RowTimes::of(
                &self.store,
                &self.runs,
                Times::of(&self.build)?,
                &(since..due),
            )
        };
        match times() {
            Ok(times) => times.to_string(),
            Err(error) => {
                format!("\n\nThe times of that time's rows do not read: {error}")
            }
        }
    }

    /// The takes from `since` until `due`, as a paragraph behind the run's text: how many rows, and what was said where a
    /// take asked. Nothing where no row was taken.
    fn takes(&self, since: Timestamp, due: Timestamp) -> String {
        let tasks = match self.store.tasks() {
            Ok(listing) => listing.tasks,
            Err(error) => {
                return format!("\n\nThe takes of that time do not read: {error}")
            }
        };
        let mut takes: Vec<(Timestamp, &str, &Taken)> = Vec::new();
        for task in &tasks {
            takes.extend(task.events.iter().filter_map(|event| match &event.body {
                Body::Taken(taken) => {
                    Some((Timestamp::from(event.at), task.id.as_str(), &**taken))
                }
                _ => None,
            }));
        }
        takes.retain(|(at, ..)| (since..due).contains(at));
        takes.sort_by_key(|(at, ..)| *at);
        if takes.is_empty() {
            return String::new();
        }
        let answers = |what: &str, of: fn(&TakeSaid) -> Option<&str>| -> Vec<String> {
            let said = takes
                .iter()
                .filter_map(|(_, task, taken)| Some((task, taken, of(&taken.said)?)));
            said.map(|(task, taken, why)| {
                format!(
                    "- {what}: {task} {}, {}: {}",
                    taken.row,
                    taken.name,
                    why.one_line()
                )
            })
            .collect()
        };
        let past = answers("past the aim", |said| said.because.as_deref());
        let alone = answers("alone", |said| said.alone.as_deref());
        let whole = answers("a big row whole", |said| said.whole.as_deref());
        let mut text = format!(
            "\n\nRows taken in that time: {}. Answers that takes asked for: {} for several rows past the aim of points, {} \
             for less though others fitted, {} for a big row kept whole.",
            takes.len(),
            past.len(),
            alone.len(),
            whole.len()
        );
        let all = [past, alone, whole].concat();
        for line in all.iter().take(QUOTED) {
            text += &format!("\n{line}");
        }
        if all.len() > QUOTED {
            text += &format!("\n- {} more", all.len() - QUOTED);
        }
        text
    }

    /// When each role of `build` that names a weekly run is due.
    pub fn schedules(build: &Build) -> Result<BTreeMap<String, Every>, WeeklyError> {
        let schedules = build.schedules()?.into_iter();
        schedules
            .map(|(role, every)| Ok((role, every.parse()?)))
            .collect()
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
    const EVERY: Duration = WEEK;
    type Told = WeeklyTold;
    type Error = WeeklyError;

    /// Until the next due time of any role.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let next = |every: &Every| Some(every.last(now).ok()? + WEEK);
        self.schedules.values().filter_map(next).min()
    }

    fn pass(
        &mut self,
        told: &mut WeeklyTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, WeeklyError> {
        let roster = self.staff.read(|_, roster| roster.clone())?;
        let mut tells = Vec::new();
        for (role, every) in &self.schedules {
            let due = every.last(now)?;
            let since = *told.due.entry(role.clone()).or_insert(due);
            let holders: Vec<_> = roster
                .members()
                .iter()
                .filter(|member| member.role == *role)
                .collect();
            if since >= due || holders.is_empty() {
                continue;
            }
            let run = format!(
                "cover {} to {} UTC; report to the {}.{}{}",
                Minute(since),
                Minute(due),
                called(MANAGER),
                self.takes(since, due),
                self.times(since, due)
            );
            // Of a worker whose chat works on pieces alone a lead hears it.
            tells.extend(holders.iter().map(|member| {
                let text = format!("Weekly run of {} due: {run}", member.name);
                Tell::notice(&member.session, text, Wake::Now)
            }));
            told.due.insert(role.clone(), due);
        }
        Ok(tells)
    }
}
