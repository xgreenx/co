//! What each version of co costs while it runs: the daemon by part and the commands by name, kept on disk for each hour
//! that a version serves. A version's first full hour is set against that of the version before, and whoever changed a
//! part that costs clearly more hears of it with both numbers.

mod compared;
mod meter;
mod ran;
mod table;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process;
use std::sync::Arc;
use std::time::Duration;

use co_core::{Home, IfThere as _, Refusal};
use co_messages::members::KeptStaff;
use co_sys::{Process, Spent, Used};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use compared::{Compared, Costed};
pub use meter::{Cost, Metered, Part};
pub use ran::Ran;
pub use table::Table;

use crate::duty::{Duty, Tell};
use crate::program::Program;
use crate::state::{StateError, StateFile};

/// The folder of the hours in co's state.
const FOLDER: &str = "costs";
/// How often what was counted is written down.
const EVERY: Duration = Duration::from_secs(60);
/// How long a version serves until an hour of it is full.
const FULL: Duration = Duration::from_secs(60 * 60);
/// How long an hour is kept.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// An hour that a version served, or as much of it as passed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hour {
    /// The version, as `co --version` names it.
    pub version: String,
    /// The commit it was built at; none for a development build.
    pub commit: Option<String>,
    /// When it began.
    pub began: Timestamp,
    /// How much of it was served, in milliseconds: a stopped daemon's time is no part of it.
    pub served_ms: u64,
    /// The whole daemon.
    pub whole: Cost,
    /// Its parts: `duty offers`, `route stages.read`.
    pub parts: BTreeMap<String, Cost>,
    /// How long each run of a command took, in milliseconds.
    pub commands: BTreeMap<String, Vec<u32>>,
}

impl Hour {
    /// Whether a whole hour was served.
    pub fn is_full(&self) -> bool {
        u128::from(self.served_ms) >= FULL.as_millis()
    }

    /// How many times as much an hour at its pace has: an hour can last longer, since nothing is written down under the
    /// owner's hold.
    fn times(&self) -> f64 {
        FULL.as_millis() as f64 / self.served_ms.max(1) as f64
    }

    /// The commands that ran in it.
    pub fn runs(&self) -> usize {
        self.commands.values().map(Vec::len).sum()
    }

    /// Adds what the daemon spent over `served`.
    fn add(
        &mut self,
        served: Duration,
        (spent, used): (Spent, Used),
        parts: BTreeMap<String, Cost>,
        commands: BTreeMap<String, Vec<u32>>,
    ) {
        self.served_ms += u64::try_from(served.as_millis()).unwrap_or(u64::MAX);
        self.whole += Cost {
            turns: 1,
            own_us: Cost::micros(spent.own),
            children_us: Cost::micros(spent.children),
            ..Cost::from(used)
        };
        for (part, cost) in parts {
            *self.parts.entry(part).or_default() += cost;
        }
        for (command, times) in commands {
            self.commands.entry(command).or_default().extend(times);
        }
    }
}

/// The hours on disk, a file for each.
#[derive(Clone, Debug)]
pub struct Hours {
    folder: PathBuf,
}

impl Hours {
    /// Those under `home`.
    pub fn of(home: &Home) -> Hours {
        Hours {
            folder: home.state().join(FOLDER),
        }
    }

    fn path(&self, began: Timestamp) -> PathBuf {
        self.folder.join(format!("{}.json", began.as_second()))
    }

    /// When each hour began, the oldest first, as the files' names tell.
    fn begun(&self) -> Result<Vec<Timestamp>, StateError> {
        let unread = |error| StateError::Read {
            path: self.folder.clone(),
            error,
        };
        let mut begun = Vec::new();
        for entry in fs::read_dir(&self.folder)
            .if_there()
            .map_err(unread)?
            .into_iter()
            .flatten()
        {
            let name = entry.map_err(unread)?.file_name();
            let second = name.to_str().and_then(|name| name.strip_suffix(".json")?.parse().ok());
            begun.extend(second.and_then(|second| Timestamp::from_second(second).ok()));
        }
        begun.sort_unstable();
        Ok(begun)
    }

    fn hour(&self, began: Timestamp) -> Result<StateFile<Hour>, StateError> {
        StateFile::open(self.path(began))
    }

    /// Every hour, the oldest first.
    pub fn all(&self) -> Result<Vec<Hour>, StateError> {
        let hours = self.begun()?.into_iter();
        hours.map(|began| Ok(self.hour(began)?.state().clone())).collect()
    }
}

/// Why a pass wrote nothing down or told nobody.
#[derive(Debug, thiserror::Error)]
pub enum CostsError {
    /// An hour did not read or save.
    #[error(transparent)]
    Hour(#[from] StateError),
    /// The folder or the commands' times.
    #[error("the commands' times: {0}")]
    Commands(#[from] io::Error),
    /// The system tells nothing of the daemon itself.
    #[error("the system does not tell what this process has used")]
    Untold,
    /// The members.
    #[error(transparent)]
    Staff(#[from] Refusal),
}

/// The program that runs.
pub struct Serving {
    /// Its version, as `co --version` names it.
    pub version: String,
    /// The commit it was built at; none for a development build.
    pub commit: Option<String>,
    /// Tells what changed since the version before; none for a development build.
    pub program: Option<Arc<dyn Program>>,
}

/// The duty: one pass a minute, which writes down what was counted since the last.
pub struct Costs {
    /// The hours.
    hours: Hours,
    /// The commands' times.
    ran: Ran,
    serving: Serving,
    /// The members and the requests they linked.
    staff: Arc<KeptStaff>,
    /// The time up to which it is written down; at first the daemon's start.
    until: Timestamp,
    /// What the daemon had used by then.
    spent: Spent,
    /// What it had asked for by then.
    used: Used,
    /// The hour that goes on; none at the start and once one is full, when the hours on disk are read.
    open: Option<StateFile<Hour>>,
    /// Whether an hour may have become full that no pass compared yet.
    due: bool,
}

/// What the duty keeps between passes: the versions whose first full hour was compared and is still on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostsTold {
    compared: BTreeSet<String>,
}

impl Costs {
    /// The duty of the program `serving`, which starts at `until` and keeps its hours under `home`.
    pub fn of(home: &Home, serving: Serving, staff: Arc<KeptStaff>, until: Timestamp) -> Costs {
        Costs {
            hours: Hours::of(home),
            ran: Ran::of(home),
            serving,
            staff,
            until,
            spent: Spent::default(),
            used: Used::default(),
            open: None,
            due: true,
        }
    }

    /// The hour that goes on, or a new one from `until`; of the earlier ones what is older than [`KEPT`] goes.
    fn open(&self) -> Result<StateFile<Hour>, CostsError> {
        fs::create_dir_all(&self.hours.folder)?;
        let mut begun = self.hours.begun()?;
        let newest = begun.pop();
        for old in begun {
            if Duration::try_from(self.until.duration_since(old)).is_ok_and(|age| age > KEPT) {
                fs::remove_file(self.hours.path(old)).if_there()?;
            }
        }
        if let Some(newest) = newest {
            let file = self.hours.hour(newest)?;
            if file.state().version == self.serving.version && !file.state().is_full() {
                return Ok(file);
            }
        }
        Ok(self.hours.hour(self.until)?)
    }

    /// Writes down what was counted until `now`; whether that hour is full.
    fn write(&mut self, now: Timestamp) -> Result<bool, CostsError> {
        let own = Process(process::id().cast_signed()).spent().ok_or(CostsError::Untold)?;
        let asked = Used::by_the_process();
        let mut file = match self.open.take() {
            Some(file) => file,
            None => self.open()?,
        };
        let mut hour = file.state().clone();
        if hour.version.is_empty() {
            hour = Hour {
                version: self.serving.version.clone(),
                commit: self.serving.commit.clone(),
                began: self.until,
                ..Hour::default()
            };
        }
        let since = Spent {
            own: own.own.saturating_sub(self.spent.own),
            children: own.children.saturating_sub(self.spent.children),
            read: own.read.saturating_sub(self.spent.read),
        };
        let served = Duration::try_from(now.duration_since(self.until)).unwrap_or_default();
        hour.add(
            served,
            (since, asked - self.used),
            Part::take(),
            self.ran.take(&self.serving.version)?,
        );
        (self.until, self.spent, self.used) = (now, own, asked);
        file.save(&hour)?;
        let full = hour.is_full();
        self.open = (!full).then_some(file);
        Ok(full)
    }
}

impl Duty for Costs {
    const NAME: &'static str = "costs";
    const EVERY: Duration = EVERY;
    type Told = CostsTold;
    type Error = CostsError;

    fn pass(&mut self, told: &mut CostsTold, now: Timestamp) -> Result<Vec<Tell>, CostsError> {
        self.due |= self.write(now)?;
        if !self.due || told.compared.contains(&self.serving.version) {
            return Ok(Vec::new());
        }
        let hours = self.hours.all()?;
        let Some(first) = hours
            .iter()
            .find(|hour| hour.version == self.serving.version && hour.is_full())
        else {
            self.due = false;
            return Ok(Vec::new());
        };
        let tells = match Compared::before(&hours, first) {
            Some(compared) => {
                let brought = compared
                    .brought(self.serving.program.as_deref())
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "costs: a team lead hears of them all, since no request is known");
                        Vec::new()
                    });
                compared.tells(&brought, &self.staff)?
            }
            None => Vec::new(),
        };
        told.compared.insert(self.serving.version.clone());
        told.compared
            .retain(|version| hours.iter().any(|hour| hour.version == *version));
        self.due = false;
        Ok(tells)
    }
}
