//! What each version of co costs while it runs: the daemon by part and the commands by name, kept on disk for each stretch
//! of eight minutes that a version serves. A version's first full stretch is set against each of the versions before, and
//! whoever changed a part that costs clearly more hears of it with both numbers. Once it has a few, the middle of them is set
//! against the middle of those before: a rise that stays shows there, though it is below the dearest stretch before.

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
    Sha,
    company::PROGRAM_REPOSITORY,
    daemon::StoreId,
};
use co_github::{
    GitHub,
    Part,
    Work,
};
use co_messages::members::KeptStaff;
use co_sys::{
    OwnFolder as _,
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

use self::{
    compared::Brought,
    ran::Times,
};
use crate::{
    broughtby::BroughtBy as _,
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

/// The folder of the stretches in a company's state, and of its commands' times in its members'.
const FOLDER: &str = "costs";
/// How often what was counted is written down.
const EVERY: Duration = Duration::from_secs(60);
/// How long a version serves until a stretch of it is full: what nearly each one reaches before the next serves. The
/// stretches of two versions are as long as each other, or a start would weigh more in the shorter one.
const FULL: Duration = Duration::from_secs(8 * 60);
/// How long a stretch may last to be compared. It can last longer, since nothing is written down under the owner's hold,
/// and an earlier co kept whole hours.
const LONGEST: Duration = Duration::from_secs(12 * 60);
/// How long a stretch is kept.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// With how many versions before it a version is compared. What a part does only now and then falls into some stretches and
/// not into others, so against one version alone nearly every version seems to cost more somewhere.
const EARLIER: usize = 3;
/// How many stretches of a version tell by their middle what it costs all the time: forty minutes of it.
const STEADY: usize = 5;

/// How far before a version's first full stretch the last times are looked for that a part ran which seldom does.
const BACK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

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

    /// It without what `other`, a part of it, cost.
    fn without(self, other: Cost) -> Cost {
        Cost {
            turns: self.turns.saturating_sub(other.turns),
            own_us: self.own_us.saturating_sub(other.own_us),
            children_us: self.children_us.saturating_sub(other.children_us),
            read: self.read.saturating_sub(other.read),
            programs: self.programs.saturating_sub(other.programs),
        }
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

/// Eight minutes that a version served, or as much of it as passed. A later version reads it too: a field it lacks
/// is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stretch {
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
    /// How long each run of a command took that did its work, in milliseconds.
    pub commands: BTreeMap<String, Vec<u32>>,
    /// The same of the runs that did not. An earlier co counted them among `commands`.
    pub refused: BTreeMap<String, Vec<u32>>,
}

impl Stretch {
    /// Whether a whole stretch was served.
    pub fn is_full(&self) -> bool {
        u128::from(self.served_ms) >= FULL.as_millis()
    }

    /// Whether it lasted too long to stand beside another.
    fn is_long(&self) -> bool {
        u128::from(self.served_ms) > LONGEST.as_millis()
    }

    /// Whether it is as long as those that are compared.
    fn is_comparable(&self) -> bool {
        self.is_full() && !self.is_long()
    }

    /// How many times as much a stretch at its pace has: a stretch can last longer, since nothing is written down under the
    /// owner's hold.
    fn times(&self) -> f64 {
        FULL.as_millis() as f64 / self.served_ms.max(1) as f64
    }

    /// What `what` cost in it; nothing for a command, whose times stand by themselves.
    fn cost_of(&self, what: &Costed) -> Cost {
        match what {
            Costed::Whole => self.whole,
            Costed::Part(part) => self.parts.get(part).copied().unwrap_or_default(),
            Costed::Command(_) => Cost::default(),
        }
    }

    /// What of the whole daemon's cost belongs to none of its parts.
    fn unnamed(&self) -> Cost {
        let named = self.parts.values().fold(Cost::default(), |mut all, part| {
            all += *part;
            all
        });
        Cost {
            turns: 0,
            ..self.whole.without(named)
        }
    }

    /// The commands that ran in it.
    pub fn runs(&self) -> usize {
        let ran = self.commands.values().chain(self.refused.values());
        ran.map(Vec::len).sum()
    }

    /// Adds what the daemon spent over `served`.
    fn add(
        &mut self,
        served: Duration,
        whole: Work,
        parts: BTreeMap<Part, Work>,
        ran: Times,
    ) {
        self.served_ms += u64::try_from(served.as_millis()).unwrap_or(u64::MAX);
        self.whole += Cost::from(whole);
        for (part, work) in parts {
            *self.parts.entry(part.to_string()).or_default() += Cost::from(work);
        }
        for (command, times) in ran.done {
            self.commands.entry(command).or_default().extend(times);
        }
        for (command, times) in ran.refused {
            self.refused.entry(command).or_default().extend(times);
        }
    }
}

/// The stretches on disk, a file for each.
#[derive(Clone, Debug)]
pub struct Stretches {
    folder: PathBuf,
}

impl Stretches {
    /// Those of the company whose store is `id`, under `home`.
    pub fn of(home: &Home, id: &StoreId) -> Stretches {
        Stretches {
            folder: home.state_dir(id).join(FOLDER),
        }
    }

    /// Those that earlier versions kept in one folder for every company under `home`.
    fn shared(home: &Home) -> Stretches {
        Stretches {
            folder: home.state().join(FOLDER),
        }
    }

    fn path(&self, stretch: &Kept) -> PathBuf {
        self.folder.join(format!(
            "{} {}.json",
            stretch.began.as_second(),
            stretch.version
        ))
    }

    /// The stretches there are, the oldest first, as the files' names tell.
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

    /// What the daemon worked in the stretches that began since `since`, whichever version served them.
    pub(crate) fn since(&self, since: Timestamp) -> Result<Worked, StateError> {
        let mut worked = Worked::default();
        for stretch in self.kept()?.iter().filter(|stretch| stretch.began >= since) {
            let file = self.file(stretch)?;
            worked.own += Duration::from_micros(file.state().whole.own_us);
            worked.commands += file.state().runs();
        }
        Ok(worked)
    }

    fn file(&self, stretch: &Kept) -> Result<StateFile<Stretch>, StateError> {
        StateFile::open(self.path(stretch))
    }

    fn first_full<'k>(
        &self,
        stretches: impl IntoIterator<Item = &'k Kept>,
    ) -> Result<Option<Stretch>, StateError> {
        for stretch in stretches {
            let file = self.file(stretch)?;
            if file.state().is_full() {
                return Ok(Some(file.state().clone()));
            }
        }
        Ok(None)
    }

    /// The newest version's last full stretch, or the one that goes on while it has none; none before the first.
    pub fn newest(&self) -> Result<Option<Stretch>, StateError> {
        let kept = self.kept()?;
        let Some(newest) = kept.last() else {
            return Ok(None)
        };
        let own = kept
            .iter()
            .rev()
            .filter(|stretch| stretch.version == newest.version);
        match self.first_full(own)? {
            Some(full) => Ok(Some(full)),
            None => Ok(Some(self.file(newest)?.state().clone())),
        }
    }

    /// For each of `parts` the last [`EARLIER`] of `stretches`, the newest first, in which it ran, or as many as there are; none
    /// for a part that ran in none. Only a stretch as long as those compared counts. No more are read than it takes.
    fn ran_in<'k>(
        &self,
        mut parts: BTreeSet<String>,
        stretches: impl IntoIterator<Item = &'k Kept>,
    ) -> Result<BTreeMap<String, Vec<Stretch>>, StateError> {
        let mut ran: BTreeMap<String, Vec<Stretch>> = BTreeMap::new();
        for stretch in stretches {
            if parts.is_empty() {
                break;
            }
            let file = self.file(stretch)?;
            let stretch = file.state();
            if !stretch.is_comparable() {
                continue;
            }
            parts.retain(|part| {
                if !stretch.parts.contains_key(part) {
                    return true;
                }
                let times = ran.entry(part.clone()).or_default();
                times.push(stretch.clone());
                times.len() < EARLIER
            });
        }
        Ok(ran)
    }

    /// The first [`STEADY`] stretches of `version` that can be compared; none while it has fewer.
    pub(crate) fn steady(
        &self,
        version: &str,
    ) -> Result<Option<Vec<Stretch>>, StateError> {
        let mut found = Vec::new();
        for stretch in self.kept()?.iter().filter(|one| one.version == version) {
            let file = self.file(stretch)?;
            if file.state().is_comparable() {
                found.push(file.state().clone());
            }
            if found.len() == STEADY {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// The first full stretch of `version` against each one of the last [`EARLIER`] versions before it whose first can be
    /// compared, or of as many as there are; none without any. One that lasted too long is passed over. The stretches of
    /// other versions are read only for a part that costs enough to be told and that one of those before lacks.
    pub fn compared(&self, version: &str) -> Result<Option<Compared>, StateError> {
        let kept = self.kept()?;
        let first = |stretches: &mut dyn Iterator<Item = &Kept>| {
            let full = self.first_full(stretches)?;
            Ok::<_, StateError>(full.filter(|stretch| !stretch.is_long()))
        };
        let Some(now) =
            first(&mut kept.iter().filter(|stretch| stretch.version == version))?
        else {
            return Ok(None);
        };
        let mut looked = BTreeSet::from([version]);
        let began = now.began;
        let before = || kept.iter().filter(|stretch| stretch.began < began);
        let mut versions = 0;
        let mut found = Vec::new();
        for earlier in before().rev() {
            if !looked.insert(&earlier.version) {
                continue;
            }
            let mut own = before().filter(|stretch| stretch.version == earlier.version);
            let Some(begun) = first(&mut own)? else {
                continue;
            };
            found.push(begun);
            for later in own {
                let file = self.file(later)?;
                if file.state().is_comparable() {
                    found.push(file.state().clone());
                }
            }
            versions += 1;
            if versions == EARLIER {
                break;
            }
        }
        if found.is_empty() {
            return Ok(None);
        }
        let mut compared = Compared {
            before: found,
            now,
            seldom: BTreeMap::new(),
        };
        let week = before().rev().take_while(|stretch| {
            Duration::try_from(began.duration_since(stretch.began))
                .is_ok_and(|ago| ago <= BACK)
        });
        compared.seldom = self.ran_in(compared.lacked(), week)?;
        Ok(Some(compared))
    }
}

/// A stretch's file by its name, `1798254581 main at 4a9252e1.json`.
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
    /// A stretch did not read or save.
    #[error(transparent)]
    Stretch(#[from] StateError),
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
pub struct Costs<G> {
    /// Tells the requests of the program's commits.
    github: Arc<G>,
    /// The stretches.
    stretches: Stretches,
    /// Where earlier versions kept them.
    shared: Stretches,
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
    /// The stretch that goes on; none at the start and once one is full, when the stretches on disk are read.
    open: Option<StateFile<Stretch>>,
    /// Whether a stretch may have become full that no pass compared yet.
    due: bool,
}

/// What the duty keeps between passes: versions of which a stretch is still on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostsTold {
    /// Those whose first full stretch was compared.
    compared: BTreeSet<String>,
    /// Those of which the middle stretch was.
    #[serde(default)]
    steady: BTreeSet<String>,
}

impl CostsTold {
    /// Whether the company compared a version of `kept`, so that its daemon wrote stretches there.
    fn knows(&self, kept: &[Kept]) -> bool {
        kept.iter()
            .any(|stretch| self.compared.contains(&stretch.version))
    }
}

impl<G: GitHub> Costs<G> {
    /// The duty of the program `serving`, which starts at `until` and keeps the stretches of the company `id` under `home`;
    /// `github` tells the requests of its commits.
    pub fn of(
        github: Arc<G>,
        (home, id): (&Home, &StoreId),
        serving: Serving,
        staff: Arc<KeptStaff>,
        until: Timestamp,
    ) -> Costs<G> {
        Costs {
            github,
            stretches: Stretches::of(home, id),
            shared: Stretches::shared(home),
            ran: Ran::of(home, id),
            serving,
            staff,
            until,
            spent: Spent::default(),
            used: Used::default(),
            open: None,
            due: true,
        }
    }

    /// Takes the stretches of the folder that all companies shared, where this one wrote there and has no folder of its own.
    fn take_shared(&self, told: &CostsTold) -> Result<(), CostsError> {
        let own = &self.stretches.folder;
        if own.try_exists()? || !told.knows(&self.shared.kept()?) {
            return Ok(());
        }
        own.parent().unwrap_or(own).make_own()?;
        fs::rename(&self.shared.folder, own)?;
        Ok(Ran::clear(own)?)
    }

    /// The stretch that goes on, or a new one from `until`; of the earlier ones what is older than [`KEPT`] goes.
    fn open(&self) -> Result<StateFile<Stretch>, CostsError> {
        self.stretches.folder.make_own()?;
        self.ran.open()?;
        let mut kept = self.stretches.kept()?;
        let newest = kept.pop();
        for old in kept {
            if Duration::try_from(self.until.duration_since(old.began))
                .is_ok_and(|age| age > KEPT)
            {
                fs::remove_file(self.stretches.path(&old)).if_there()?;
            }
        }
        if let Some(newest) =
            newest.filter(|newest| newest.version == self.serving.version)
        {
            let file = self.stretches.file(&newest)?;
            if !file.state().is_full() {
                return Ok(file);
            }
        }
        let new = Kept {
            began: self.until,
            version: self.serving.version.clone(),
        };
        Ok(self.stretches.file(&new)?)
    }

    /// The requests that came since the last version before the one `compared`, with their files.
    fn brought(&self, compared: &Compared) -> Result<Vec<Brought>, Refusal> {
        let program = self.serving.program.as_deref();
        let arrived = compared.brought(program).map_err(Refusal::of)?;
        if arrived.is_empty() {
            return Ok(Vec::new());
        }
        let commits: Vec<Sha> = arrived.iter().map(|one| one.commit.clone()).collect();
        let repo = PROGRAM_REPOSITORY.parse()?;
        let by = self
            .github
            .brought_by(&repo, commits)
            .map_err(Refusal::of)?;
        let named = arrived.into_iter().filter_map(|one| {
            let pr = by.get(&one.commit)?.clone();
            Some(Brought {
                pr,
                files: one.files,
            })
        });
        Ok(named.collect())
    }

    /// Writes down what was counted until `now`; whether that stretch is full.
    fn write(&mut self, now: Timestamp) -> Result<bool, CostsError> {
        let own = Process(process::id().cast_signed())
            .spent()
            .ok_or(CostsError::Untold)?;
        let asked = Used::by_the_process();
        let mut file = match self.open.take() {
            Some(file) => file,
            None => self.open()?,
        };
        let mut stretch = file.state().clone();
        if stretch.version.is_empty() {
            stretch = Stretch {
                version: self.serving.version.clone(),
                commit: self.serving.commit.clone(),
                began: self.until,
                ..Stretch::default()
            };
        }
        let whole = Work {
            turns: 1,
            own: own.own.saturating_sub(self.spent.own),
            used: asked - self.used,
        };
        let served =
            Duration::try_from(now.duration_since(self.until)).unwrap_or_default();
        stretch.add(
            served,
            whole,
            Work::take(),
            self.ran.take(&self.serving.version)?,
        );
        (self.until, self.spent, self.used) = (now, own, asked);
        file.save(&stretch)?;
        let full = stretch.is_full();
        self.open = (!full).then_some(file);
        Ok(full)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Costs<G> {
    const NAME: &'static str = "costs";
    const EVERY: Duration = EVERY;
    type Told = CostsTold;
    type Error = CostsError;

    fn pass(
        &mut self,
        told: &mut CostsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, CostsError> {
        if self.open.is_none() {
            self.take_shared(told)?;
        }
        self.due |= self.write(now)?;
        let version = &self.serving.version;
        if !self.due || told.steady.contains(version) {
            return Ok(Vec::new());
        }
        let is_first = !told.compared.contains(version);
        let steady = self.stretches.steady(version)?;
        let compared = match is_first || steady.is_some() {
            true => self.stretches.compared(version)?,
            false => None,
        };
        let Some(compared) = compared else {
            self.due = false;
            return Ok(Vec::new());
        };
        let mut tells = Vec::new();
        if is_first {
            let brought = self
                .brought(&compared)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "costs: a team lead hears of them all, since no request is known");
                    Vec::new()
                });
            tells = compared.tells(&brought, &self.staff)?;
        }
        tells.extend(steady.as_deref().and_then(|own| compared.rise(own)));
        let kept = self.stretches.kept()?;
        told.compared.insert(version.clone());
        if steady.is_some() {
            told.steady.insert(version.clone());
        }
        for versions in [&mut told.compared, &mut told.steady] {
            versions
                .retain(|version| kept.iter().any(|stretch| stretch.version == *version));
        }
        self.due = false;
        Ok(tells)
    }
}
