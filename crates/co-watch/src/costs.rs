//! What each version of co costs while it runs: the daemon by part and the commands by name, kept on disk for each hour
//! that a version serves. A version's first full hour is set against that of the version before, and whoever changed a
//! part that costs clearly more hears of it with both numbers.

mod compared;
mod ran;
mod table;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    ops::AddAssign,
    path::PathBuf,
    process,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Home,
    IfThere as _,
    Refusal,
};
use co_github::{
    Part,
    Work,
};
use co_messages::members::KeptStaff;
use co_sys::{
    Process,
    Spent,
    Used,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

pub use compared::{
    Compared,
    Costed,
};
pub use ran::Ran;
pub use table::Table;

use crate::{
    checks::Worked,
    duty::{
        Duty,
        Tell,
    },
    program::Program,
    state::{
        StateError,
        StateFile,
    },
};

/// The folder of the hours in co's state.
const FOLDER: &str = "costs";
/// How often what was counted is written down.
const EVERY: Duration = Duration::from_secs(60);
/// How long a version serves until an hour of it is full.
const FULL: Duration = Duration::from_secs(60 * 60);
/// How long an hour is kept.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What something cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cost {
    /// How often it worked.
    pub turns: u64,
    /// Its own processor time, in microseconds.
    pub own_us: u64,
    /// That of the programs it started, and of theirs.
    pub children_us: u64,
    /// The bytes of the store's files it read, and those that its programs read from a disk.
    pub read: u64,
    /// The programs it started.
    pub programs: u64,
}

impl Cost {
    /// `time` as the costs hold it.
    fn micros(time: Duration) -> u64 {
        u64::try_from(time.as_micros()).unwrap_or(u64::MAX)
    }

    /// All its processor time, in microseconds.
    pub fn core_us(&self) -> u64 {
        self.own_us + self.children_us
    }
}

impl From<Work> for Cost {
    fn from(Work { turns, own, used }: Work) -> Cost {
        Cost {
            turns,
            own_us: Cost::micros(own),
            children_us: Cost::micros(used.children),
            read: used.bytes + used.children_read,
            programs: used.programs,
        }
    }
}

impl AddAssign for Cost {
    fn add_assign(&mut self, other: Cost) {
        self.turns += other.turns;
        self.own_us += other.own_us;
        self.children_us += other.children_us;
        self.read += other.read;
        self.programs += other.programs;
    }
}

/// An hour that a version served, or as much of it as passed. A later version reads it too: a field it lacks is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
        whole: Work,
        parts: BTreeMap<Part, Work>,
        commands: BTreeMap<String, Vec<u32>>,
    ) {
        self.served_ms += u64::try_from(served.as_millis()).unwrap_or(u64::MAX);
        self.whole += Cost::from(whole);
        for (part, work) in parts {
            *self.parts.entry(part.to_string()).or_default() += Cost::from(work);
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

    fn path(&self, hour: &Kept) -> PathBuf {
        self.folder
            .join(format!("{} {}.json", hour.began.as_second(), hour.version))
    }

    /// The hours there are, the oldest first, as the files' names tell.
    fn kept(&self) -> Result<Vec<Kept>, StateError> {
        let unread = |error| StateError::Read {
            path: self.folder.clone(),
            error,
        };
        let mut kept = Vec::new();
        for entry in fs::read_dir(&self.folder)
            .if_there()
            .map_err(unread)?
            .into_iter()
            .flatten()
        {
            let name = entry.map_err(unread)?.file_name();
            kept.extend(name.to_str().and_then(Kept::named));
        }
        kept.sort_unstable();
        Ok(kept)
    }

    /// What the daemon worked in the hours that began since `since`, whichever version served them.
    pub(crate) fn since(&self, since: Timestamp) -> Result<Worked, StateError> {
        let mut worked = Worked::default();
        for hour in self.kept()?.iter().filter(|hour| hour.began >= since) {
            let file = self.file(hour)?;
            worked.own += Duration::from_micros(file.state().whole.own_us);
            worked.commands += file.state().runs();
        }
        Ok(worked)
    }

    fn file(&self, hour: &Kept) -> Result<StateFile<Hour>, StateError> {
        StateFile::open(self.path(hour))
    }

    fn first_full<'k>(
        &self,
        hours: impl IntoIterator<Item = &'k Kept>,
    ) -> Result<Option<Hour>, StateError> {
        for hour in hours {
            let file = self.file(hour)?;
            if file.state().is_full() {
                return Ok(Some(file.state().clone()));
            }
        }
        Ok(None)
    }

    /// The newest version's last full hour, or the one that goes on while it has none; none before the first.
    pub fn newest(&self) -> Result<Option<Hour>, StateError> {
        let kept = self.kept()?;
        let Some(newest) = kept.last() else {
            return Ok(None)
        };
        let own = kept
            .iter()
            .rev()
            .filter(|hour| hour.version == newest.version);
        match self.first_full(own)? {
            Some(full) => Ok(Some(full)),
            None => Ok(Some(self.file(newest)?.state().clone())),
        }
    }

    /// The first full hour of `version` against that of the last version before it that has one; none until both are
    /// there. No other hour is read.
    pub fn compared(&self, version: &str) -> Result<Option<Compared>, StateError> {
        let kept = self.kept()?;
        let Some(now) =
            self.first_full(kept.iter().filter(|hour| hour.version == version))?
        else {
            return Ok(None);
        };
        let mut looked = BTreeSet::from([version]);
        let before = || kept.iter().filter(|hour| hour.began < now.began);
        for earlier in before().rev() {
            if looked.insert(&earlier.version)
                && let Some(before) = self
                    .first_full(before().filter(|hour| hour.version == earlier.version))?
            {
                return Ok(Some(Compared { before, now }));
            }
        }
        Ok(None)
    }
}

/// An hour's file by its name, `1798254581 main at 4a9252e1.json`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    /// When it began, by the second.
    began: Timestamp,
    version: String,
}

impl Kept {
    fn named(name: &str) -> Option<Kept> {
        let (began, version) = name.strip_suffix(".json")?.split_once(' ')?;
        Some(Kept {
            began: Timestamp::from_second(began.parse().ok()?).ok()?,
            version: version.to_owned(),
        })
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
    pub fn of(
        home: &Home,
        serving: Serving,
        staff: Arc<KeptStaff>,
        until: Timestamp,
    ) -> Costs {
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
        let mut kept = self.hours.kept()?;
        let newest = kept.pop();
        for old in kept {
            if Duration::try_from(self.until.duration_since(old.began))
                .is_ok_and(|age| age > KEPT)
            {
                fs::remove_file(self.hours.path(&old)).if_there()?;
            }
        }
        if let Some(newest) =
            newest.filter(|newest| newest.version == self.serving.version)
        {
            let file = self.hours.file(&newest)?;
            if !file.state().is_full() {
                return Ok(file);
            }
        }
        let new = Kept {
            began: self.until,
            version: self.serving.version.clone(),
        };
        Ok(self.hours.file(&new)?)
    }

    /// Writes down what was counted until `now`; whether that hour is full.
    fn write(&mut self, now: Timestamp) -> Result<bool, CostsError> {
        let own = Process(process::id().cast_signed())
            .spent()
            .ok_or(CostsError::Untold)?;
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
        let whole = Work {
            turns: 1,
            own: own.own.saturating_sub(self.spent.own),
            used: asked - self.used,
        };
        let served =
            Duration::try_from(now.duration_since(self.until)).unwrap_or_default();
        hour.add(
            served,
            whole,
            Work::take(),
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

    fn pass(
        &mut self,
        told: &mut CostsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CostsError> {
        self.due |= self.write(now)?;
        if !self.due || told.compared.contains(&self.serving.version) {
            return Ok(Vec::new());
        }
        let version = &self.serving.version;
        let Some(compared) = self.hours.compared(version)? else {
            self.due = false;
            return Ok(Vec::new());
        };
        let brought = compared
            .brought(self.serving.program.as_deref())
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "costs: a team lead hears of them all, since no request is known");
                Vec::new()
            });
        let tells = compared.tells(&brought, &self.staff)?;
        let kept = self.hours.kept()?;
        told.compared.insert(self.serving.version.clone());
        told.compared
            .retain(|version| kept.iter().any(|hour| hour.version == *version));
        self.due = false;
        Ok(tells)
    }
}
