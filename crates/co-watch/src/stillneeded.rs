//! Tasks nobody may need any more: an open task without a move for [`QUIET`] is asked about, unless it waits by its
//! nature, for the owner or for a day.

use std::path::Path;
use std::{fmt, fs, io};

use co_core::{LastChange as _, Orbit};
use co_store::task::Task;
use co_store::{Need, Plan, What};
use co_usage::stamp::UtcDay as _;
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};

/// How long an open task stays without a move before its lead is asked whether it is still needed.
pub const QUIET: SignedDuration = SignedDuration::from_hours(5 * 24);

/// A task as the question reads it: its log, its plan, and the last change of a file in its folder.
pub struct Kept<'t> {
    /// The task.
    pub task: &'t Task,
    /// Its plan.
    pub plan: &'t Plan,
    /// When a file in its folder last changed, its threads' too; none where none tells.
    pub changed: Option<Timestamp>,
}

/// Whether a task is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asking {
    /// It moved within [`QUIET`].
    Moving {
        /// Its last move.
        last: Timestamp,
    },
    /// Nothing moved it for [`QUIET`]: its lead is asked.
    Due {
        /// Its last move.
        last: Timestamp,
    },
    /// It is not asked about, however long it stands.
    Spared(Spared),
}

/// Why a task is not asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spared {
    /// It never ends by its nature.
    Standing,
    /// The owner paused it.
    Paused,
    /// A question of it waits for the owner.
    Owner,
    /// It was moved to [`Orbit::Later`].
    Later,
    /// A row waits for this day, the nearest ahead: in its `after` cell or the reason it is held.
    Day(Date),
}

impl fmt::Display for Spared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Spared::Standing => f.write_str("standing"),
            Spared::Paused => f.write_str("paused by the owner"),
            Spared::Owner => f.write_str("waits for the owner"),
            Spared::Later => f.write_str("moved to later"),
            Spared::Day(day) => write!(f, "waits for {day}"),
        }
    }
}

impl Kept<'_> {
    /// When a file in `folder`, a task's, or in its `threads` last changed; none where it holds none.
    pub fn changed(folder: &Path) -> io::Result<Option<Timestamp>> {
        let mut last = None;
        for folder in [folder.to_owned(), folder.join("threads")] {
            let entries = match fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let changed = entry?.metadata()?.changed();
                last = last.max(changed);
            }
        }
        Ok(last)
    }

    /// Whether its lead is asked at `now`.
    pub fn asking(&self, now: Timestamp) -> Asking {
        if let Some(spared) = self.spared(now) {
            return Asking::Spared(spared);
        }
        let logged = self.task.events.last().map(|event| Timestamp::from(event.at));
        let last = logged.max(self.changed).unwrap_or(now);
        match now.duration_since(last) >= QUIET {
            true => Asking::Due { last },
            false => Asking::Moving { last },
        }
    }

    /// Why it is not asked about; none where nothing spares it.
    fn spared(&self, now: Timestamp) -> Option<Spared> {
        let task = self.task;
        if task.standing {
            return Some(Spared::Standing);
        }
        if task.paused.is_some() {
            return Some(Spared::Paused);
        }
        if task.owners_blockers().next().is_some() {
            return Some(Spared::Owner);
        }
        if task.moved.is_some_and(|place| place.orbit == Orbit::Later) {
            return Some(Spared::Later);
        }
        self.waits_for(now.utc_day()).map(Spared::Day)
    }

    /// The nearest day after `today` that an unfinished row waits for, by its `after` cell or the reason it is held.
    fn waits_for(&self, today: Date) -> Option<Date> {
        let rows = self.plan.rows().into_iter().filter(|row| row.unfinished());
        let days = rows.flat_map(|row| {
            let named = row.needs.iter().map(|need| need.what.clone());
            let held = row.on_hold().into_iter().flat_map(|reason| {
                let words = reason.split(|c: char| c.is_whitespace() || ",;()[]`*".contains(c));
                words
                    .map(|word| Need::of(word.trim_end_matches(['.', ':'])).what)
                    .collect::<Vec<_>>()
            });
            named.chain(held).collect::<Vec<_>>()
        });
        days.filter_map(|what| match what {
            What::Day(day) => Some(day),
            What::Row { .. } | What::Request(_) | What::Release(_) | What::Draft(_) | What::Question { .. } => None,
        })
        .filter(|day| *day > today)
        .min()
    }
}
