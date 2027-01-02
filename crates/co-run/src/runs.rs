//! The queue's folder. Each run has `<id>.json`, which says what it is; `<id>.lock`, which its process holds while it
//! lives; `<id>.build`, which what it started holds; `<id>.log`, the output; `<id>.tests`, the names of the tests that it
//! keeps to; `<id>.programs`, what it built; `<id>.waits` while its repository's script waits for a lock of its own; and
//! `<id>.out` once somebody took it out.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs::{
        self,
        File,
        TryLockError,
    },
    io::{
        self,
        Read as _,
        Seek as _,
        SeekFrom,
        Write as _,
    },
    num::NonZeroUsize,
    os::unix::fs::{
        MetadataExt as _,
        OpenOptionsExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::{
    away::Name,
    lanes::NamedTests,
};
use co_core::{
    At,
    Home,
    IfThere as _,
    LastTest,
    LeadsGroup as _,
    Refuses,
    Replace as _,
    Sha,
    StartsAlone as _,
    TaskId,
};
use co_sys::{
    NewSession as _,
    OwnFolder as _,
    Used,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use rustix::{
    io::Errno,
    process::{
        Pid,
        Signal,
        kill_process_group,
    },
};
use serde::{
    Deserialize,
    Serialize,
    de::DeserializeOwned,
};

use crate::{
    entry::{
        End,
        Entry,
        OURS,
        Out,
        Shut,
        State,
        VERSION,
        What,
    },
    lanes::Lane,
    mends,
    parts::Parts,
    picked::{
        PickedTests,
        TestNames,
    },
    programs::KIND,
    reader,
    room::RoomError,
    turn::{
        Turn,
        TurnError,
    },
};

/// Held for the moment in which a run gets its number or its turn, so two never decide at once. It holds the last
/// number given.
const ORDER: &str = "order";
/// How many numbers are looked for one by one: past that, reading the folder is quicker, and a garbled last number has no end.
const ONE_BY_ONE: u64 = 10_000;
/// Holds the number below which each run is over and says nothing more of the order, so that no look opens its files.
const SETTLED: &str = "settled";
/// How long a run told to end has before it is killed.
pub const GRACE: Duration = Duration::from_secs(10);
/// How long the files of a run that is over stay.
const KEPT: SignedDuration = SignedDuration::from_hours(7 * 24);
/// The kind of the file that has the names of the tests which a run keeps to: they can be megabytes, and each look at the
/// queue opens the run's own file.
const NAMES: &str = "tests";
/// The kind of [`Runs::github`].
const GITHUB: &str = "github";
/// The kind of [`Runs::job_log`], and how long one stays: a commit is asked about while its author works on it.
const JOB_LOG: &str = "job-log";
const JOB_LOG_KEPT: SignedDuration = SignedDuration::from_hours(24);
/// The most of a run's output that is read, from its end, in bytes.
const OUTPUT: u64 = 4 << 20;
/// How many ends say how long a command usually takes, and with how few nothing says it.
const USUAL_OF: usize = 20;
const USUAL_FROM: usize = 5;
/// Among how many of the newest numbers they are looked for: each is a file to read.
pub const USUAL_BACK: u64 = 2_000;
/// The queue's folder, among the members' clones.
const FOLDER: &str = "runs";

/// Why the queue gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum RunsError {
    /// A file of the queue.
    #[error("{path}: {source}", path = .path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file that does not read as what it is.
    #[error("{path} does not read: {source}", path = .path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// No run has this number.
    #[error("the queue has no run {0}")]
    Unknown(u64),
    /// The run ended already.
    #[error("run {id} is over: {state}")]
    Over {
        /// The run.
        id: u64,
        /// Where it stands.
        state: State,
    },
    /// The file with the names of the tests that a run keeps to is not there, or has others than the run's own file tells of.
    #[error("{} has not the names of the tests that the run keeps to", .0.display())]
    Names(PathBuf),
    /// A run builds where something is to go.
    #[error("a run goes on in the copy `{0}`: once it is over, say it again")]
    Building(String),
    /// The disk of the copies does not tell its room.
    #[error(transparent)]
    Room(#[from] RoomError),
}

impl RunsError {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> RunsError {
        let path = path.to_owned();
        move |source| RunsError::Io { path, source }
    }

    fn json(path: &Path) -> impl FnOnce(serde_json::Error) -> RunsError {
        let path = path.to_owned();
        move |source| RunsError::Json { path, source }
    }
}

impl Refuses for RunsError {}

/// How GitHub's machines ended the tests of a run, as the daemon tells the process that waits for it. That process may be
/// of another version than the daemon, so no version takes a field away or gives it another meaning.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostedEnd {
    /// Whether they passed.
    pub passed: bool,
    /// What the run's log says of them.
    pub says: String,
}

impl HostedEnd {
    /// The end that stands in `file`, which [`Runs::hears_of`] laid; none before it came.
    pub fn told(file: &Path) -> Result<Option<HostedEnd>, RunsError> {
        let laid = fs::read_to_string(file).map_err(RunsError::io(file))?;
        // The first line is the run's number, and a line without its end is still being written.
        let end = laid
            .split_inclusive('\n')
            .find(|line| line.starts_with('{') && line.ends_with('\n'));
        end.map(|line| serde_json::from_str(line).map_err(RunsError::json(file)))
            .transpose()
    }
}

/// The runs that the queue's folder holds, by number.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    /// Each run, in their order.
    pub(crate) ids: Vec<u64>,
    /// Those whose programs are kept.
    pub(crate) programs: Vec<u64>,
}

/// The queue: a folder of runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Runs {
    folder: PathBuf,
}

/// A run as its file and its locks tell of it at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Its file.
    pub entry: Entry,
    /// Where it stands.
    pub state: State,
    /// Whether its process, or what a dead one started, still holds a lock.
    alive: bool,
}

impl Seen {
    /// Whether it lives and had no turn yet.
    pub(crate) fn waits(&self) -> bool {
        self.alive && self.entry.started.is_none()
    }

    /// Since when it is over; none while it takes a place or anything of it lives. One that died has no end, so it is over
    /// since its start, or since it was added.
    pub(crate) fn over_since(&self) -> Option<Timestamp> {
        let entry = &self.entry;
        let since = entry.ended.or(entry.started).unwrap_or(entry.added);
        (!self.state.open() && !self.alive).then(|| since.into())
    }
}

/// A run's place in the queue: its file, and the lock that keeps it.
#[derive(Debug)]
#[must_use = "the place goes when this is dropped"]
pub struct Place {
    entry: Entry,
    lock: File,
    log: File,
}

/// Where a run that waits stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It can't go before one of these has ended or left its lane. More may be ahead of it.
    Behind(Vec<(u64, Lane)>),
    /// It goes next, at this place of its lane.
    First(usize),
    /// It goes at once and takes no place.
    Aside,
}

impl Standing {
    /// Where `mine` stands on another machine, beside `others` and the runs whose files do not read.
    fn apart(
        mine: &Entry,
        others: &[Seen],
        parts: &Parts,
        places: NonZeroUsize,
        unread: Vec<(u64, Lane)>,
    ) -> Standing {
        if !mine.what.takes_place_there() {
            return Standing::Aside;
        }
        let there = others
            .iter()
            .filter(|seen| seen.alive)
            .map(|seen| &seen.entry);
        let there =
            there.filter(|entry| entry.what.takes_place_there() && entry.shut.is_none());
        let (going, mut waiting): (Vec<_>, Vec<_>) =
            there.partition(|entry| entry.started.is_some());
        // With one of these taken out `mine` may go before the others.
        let long = waiting
            .iter()
            .filter(|run| run.is_long() && run.id < mine.id);
        let long: Vec<_> = long.filter(|_| mine.passes.is_some()).copied().collect();
        waiting.push(mine);
        let next = parts.next(&going, waiting, places);
        let taken: BTreeSet<_> =
            going.iter().map(|entry| entry.place.unwrap_or(1)).collect();
        if unread.is_empty()
            && next.iter().any(|entry| entry.id == mine.id)
            && let Some(place) = (1..=places.get()).find(|place| !taken.contains(place))
        {
            return Standing::First(place);
        }
        // Those that go too: with one of them gone a member has fewer, so the order may be another.
        let before = going
            .iter()
            .chain(&next)
            .filter(|entry| entry.id != mine.id);
        let mut behind = unread;
        behind.extend(before.map(|entry| (entry.id, entry.what.lane)));
        for run in long {
            if !behind.iter().any(|(id, _)| *id == run.id) {
                behind.push((run.id, run.what.lane));
            }
        }
        Standing::Behind(behind)
    }
}

/// What runs are for: a task each, with the row that a run names.
pub type Queued = BTreeSet<(TaskId, Option<String>)>;

/// What a look at some runs found.
#[derive(Debug, Default)]
pub struct Looked {
    /// Those that read, by number.
    pub seen: Vec<Seen>,
    /// The numbers of those whose files did not open or read this time, as with too many open files: the next look may
    /// read them. One whose file is gone, or holds no run, is not among them.
    pub unread: BTreeSet<u64>,
}

/// The runs somebody found over, which never come back: it reads none of them again. One that went alone is kept, for
/// the order of the runs asks when it ended.
#[derive(Debug, Default)]
pub struct Over(BTreeMap<u64, Option<Seen>>);

impl Over {
    /// Keeps `seen` where it is over.
    fn keep(&mut self, seen: &Seen) {
        if !seen.alive {
            self.0
                .insert(seen.entry.id, seen.entry.what.alone.then(|| seen.clone()));
        }
    }
}

/// A run ahead of a waiting one.
struct Ahead {
    entry: Entry,
    /// Whether the waiting one goes only once this one is gone, whatever places are free.
    bars: bool,
}

/// The queue's order, held: nobody else gets a number or a turn.
#[derive(Debug)]
pub(crate) struct Order(File);

impl Order {
    /// The next number: past the last one given, and past `highest` of the folder's runs where that is lost.
    fn next(&mut self, highest: u64) -> io::Result<u64> {
        let mut last = Vec::new();
        self.0.read_to_end(&mut last)?;
        let last = String::from_utf8_lossy(&last).trim().parse().unwrap_or(0);
        let next = highest.max(last).checked_add(1).unwrap_or(highest + 1);
        self.0.set_len(0)?;
        self.0.rewind()?;
        self.0.write_all(format!("{next}\n").as_bytes())?;
        Ok(next)
    }
}

impl Runs {
    /// The machine's queue, under the members' work folder of `home`.
    pub fn home(home: &Home) -> Result<Runs, RunsError> {
        Runs::at(home.work().join(FOLDER))
    }

    /// The queue in `folder`, which is made, for its owner alone, where it is missing.
    pub fn at(folder: impl Into<PathBuf>) -> Result<Runs, RunsError> {
        let folder = folder.into();
        folder.make_own().map_err(RunsError::io(&folder))?;
        Ok(Runs { folder })
    }

    /// The folder, where each change of a run's stand but its death changes a file.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The folder that keeps which commits may go to another machine.
    pub fn searched(&self) -> PathBuf {
        self.folder.join("searched")
    }

    pub(crate) fn file(&self, id: u64, kind: &str) -> PathBuf {
        self.folder.join(format!("{id}.{kind}"))
    }

    /// The file by which the run that pushed `commit` hears how GitHub's machines ended it, once [`Runs::hears_of`] laid it.
    pub fn github(&self, commit: &Sha) -> PathBuf {
        self.folder.join(format!("{commit}.{GITHUB}"))
    }

    /// Lays [`Runs::github`] for run `id`, so that the end of its tests is written there.
    pub fn hears_of(&self, commit: &Sha, id: u64) -> Result<PathBuf, RunsError> {
        let file = self.github(commit);
        fs::write(&file, format!("{id}\n")).map_err(RunsError::io(&file))?;
        Ok(file)
    }

    /// The run that pushed `commit`, by the first line of [`Runs::github`]; none where no such file stands.
    pub(crate) fn pushed(&self, commit: &Sha) -> Result<Option<u64>, RunsError> {
        let file = self.github(commit);
        let laid = fs::read_to_string(&file).if_there();
        let laid = laid.map_err(RunsError::io(&file))?;
        Ok(laid.and_then(|laid| laid.lines().next()?.parse().ok()))
    }

    fn job_log_file(&self, job: u64) -> PathBuf {
        self.folder.join(format!("{job}.{JOB_LOG}"))
    }

    /// The log kept of `job`, a job of GitHub, whose numbers no two repositories share; none where none is kept.
    pub fn job_log(&self, job: u64) -> Result<Option<String>, RunsError> {
        let file = self.job_log_file(job);
        let kept = fs::read_to_string(&file).if_there();
        kept.map_err(RunsError::io(&file))
    }

    /// Keeps `log`, that of the ended `job`, which never changes.
    pub fn keep_job_log(&self, job: u64, log: &str) -> Result<(), RunsError> {
        let file = self.job_log_file(job);
        file.replace_with(log.as_bytes())
            .map_err(RunsError::io(&file))
    }

    /// Removes each [`Runs::github`] that nothing was written to for [`KEPT`] before `now`, as the process of its run died,
    /// and each log of a job kept for [`JOB_LOG_KEPT`].
    pub fn drop_unheard(&self, now: At) -> Result<(), RunsError> {
        let unread = |error| RunsError::io(&self.folder)(error);
        for file in fs::read_dir(&self.folder).map_err(unread)? {
            let path = file.map_err(unread)?.path();
            let stays = match path.extension().and_then(OsStr::to_str) {
                Some(GITHUB) => KEPT,
                Some(JOB_LOG) => JOB_LOG_KEPT,
                _ => continue,
            };
            let written = path.metadata().and_then(|file| file.modified());
            let written = written.if_there().map_err(RunsError::io(&path))?;
            let written = written.and_then(|at| Timestamp::try_from(at).ok());
            if written.is_some_and(|at| Timestamp::from(now).duration_since(at) >= stays)
            {
                fs::remove_file(&path)
                    .if_there()
                    .map_err(RunsError::io(&path))?;
            }
        }
        Ok(())
    }

    /// The number of each run whose [`Runs::github`] stands, by the commit that it pushed.
    fn all_pushed(&self) -> Result<Vec<(Sha, u64)>, RunsError> {
        let unread = |error| RunsError::io(&self.folder)(error);
        let mut pushed = Vec::new();
        for file in fs::read_dir(&self.folder).map_err(unread)? {
            let path = file.map_err(unread)?.path();
            let kind = path.extension().and_then(OsStr::to_str);
            let commit = path.file_stem().and_then(OsStr::to_str);
            let commit = commit.and_then(|commit| commit.parse::<Sha>().ok());
            let Some(commit) = commit.filter(|_| kind == Some(GITHUB)) else {
                continue;
            };
            if let Some(id) = self.pushed(&commit)? {
                pushed.push((commit, id));
            }
        }
        Ok(pushed)
    }

    /// The commit that run `id` pushed for GitHub's machines; none where it pushed none.
    pub fn commit_on_github(&self, id: u64) -> Result<Option<Sha>, RunsError> {
        let mut pushed = self.all_pushed()?.into_iter();
        Ok(pushed.find_map(|(commit, run)| (run == id).then_some(commit)))
    }

    /// Each open run that has not heard yet how GitHub's machines ended it, by the commit that it pushed.
    pub fn on_github(&self) -> Result<Vec<(Sha, What)>, RunsError> {
        let mut waiting = Vec::new();
        for (commit, id) in self.all_pushed()? {
            if HostedEnd::told(&self.github(&commit))?.is_some() {
                continue;
            }
            match self.one(id) {
                Ok(seen) if seen.state.open() => waiting.push((commit, seen.entry.what)),
                Ok(_) | Err(RunsError::Unknown(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(waiting)
    }

    /// Tells the run that pushed `commit` how GitHub's machines ended it; nothing where none waits for that.
    pub fn ended_on_github(
        &self,
        commit: &Sha,
        end: &HostedEnd,
    ) -> Result<(), RunsError> {
        let file = self.github(commit);
        let laid = fs::OpenOptions::new().append(true).open(&file).if_there();
        let Some(mut laid) = laid.map_err(RunsError::io(&file))? else {
            return Ok(());
        };
        let mut line = serde_json::to_string(end).map_err(RunsError::json(&file))?;
        line.push('\n');
        laid.write_all(line.as_bytes())
            .map_err(RunsError::io(&file))
    }

    /// Where a run's output stands.
    pub fn log(&self, id: u64) -> PathBuf {
        self.file(id, "log")
    }

    /// The end of a run's output; what is no text in it is replaced.
    pub fn output(&self, id: u64) -> Result<String, RunsError> {
        let path = self.log(id);
        let mut bytes = Vec::new();
        File::open(&path)
            .and_then(|mut log| {
                let length = log.metadata()?.len();
                log.seek(SeekFrom::Start(length.saturating_sub(OUTPUT)))?;
                log.take(OUTPUT).read_to_end(&mut bytes)
            })
            .map_err(RunsError::io(&path))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(crate) fn own(path: &Path) -> Result<File, RunsError> {
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(RunsError::io(path))
    }

    /// The file at `path`, locked for its holder alone.
    fn locked(path: &Path) -> Result<File, RunsError> {
        let file = Runs::own(path)?;
        file.lock().map_err(RunsError::io(path))?;
        Ok(file)
    }

    /// Moves a waiting or a returned run to the lane `entry` names now, and gives its new lock. A lock of its own in the
    /// old one's place lets those that waited for the old one look again, and the run never looks dead.
    pub(crate) fn moved(&self, entry: &Entry) -> Result<File, RunsError> {
        let (next, path) = (self.file(entry.id, "next"), self.file(entry.id, "lock"));
        let lock = Runs::locked(&next)?;
        self.write(entry)?;
        fs::rename(&next, &path).map_err(RunsError::io(&path))?;
        Ok(lock)
    }

    /// The queue's order, once nobody else holds it.
    pub(crate) fn order(&self) -> Result<Order, RunsError> {
        Runs::locked(&self.folder.join(ORDER)).map(Order)
    }

    /// The lock of a run whose turn has come, which what it starts holds for as long as any of it lives.
    pub(crate) fn build(&self, id: u64) -> Result<File, RunsError> {
        Runs::locked(&self.file(id, "build"))
    }

    /// A place at the end of the queue, or ahead of those that wait where the run has a reason for it.
    pub fn add(&self, what: What, added: At) -> Result<Place, RunsError> {
        let mut order = self.order()?;
        // One look at the folder for all of it: it holds the files of every run of a week, and others wait for the order.
        let listed = self.listed()?;
        if let Err(error) = self.drop_old_programs(&listed, added) {
            tracing::warn!(%error, "co_run::runs::Runs::add: programs of old runs stay");
        }
        self.prune(&listed, added);
        let settled = self.settle(added).unwrap_or_else(|error| {
            tracing::warn!(%error, "co_run::runs::Runs::add: the runs that are over are read again");
            0
        });
        let highest = listed
            .ids
            .last()
            .copied()
            .unwrap_or(0)
            .max(settled.saturating_sub(1));
        let id = order
            .next(highest)
            .map_err(RunsError::io(&self.folder.join(ORDER)))?;
        let is_short = what.lane == Lane::Away && what.is_short();
        let seen = is_short.then(|| self.unsettled()).transpose()?;
        let passes = seen.map(|seen| Parts::passes(&seen));
        let lock = Runs::locked(&self.file(id, "lock"))?;
        let log = Runs::own(&self.log(id))?;
        let entry = Entry {
            v: VERSION,
            id,
            what,
            added,
            passes,
            process: None,
            started: None,
            place: None,
            quiet: false,
            slow_server: None,
            compiled_anew: BTreeSet::new(),
            shut: None,
            losses: 0,
            unsigned: 0,
            cleared: None,
            unsent: None,
            ended: None,
            end: None,
            tested: None,
            tells: None,
            finds: None,
        };
        self.write(&entry)?;
        Ok(Place { entry, lock, log })
    }

    /// Moves the number below which each run is settled past those that are over by `now`, and gives it. The caller holds
    /// the queue's order, so one writes it at a time.
    fn settle(&self, now: At) -> Result<u64, RunsError> {
        let from = self.settled();
        let (mut over, mut first, mut oldest, mut next) = (Vec::new(), None, now, from);
        for id in self.ids_from(from)? {
            match self.one(id) {
                Ok(seen) if seen.alive => {
                    (first, oldest) = (Some(id), seen.entry.added);
                    break;
                }
                Ok(seen) => over.push(seen),
                Err(_) if !self.lives(id)? => {}
                Err(error) => return Err(error),
            }
            next = id + 1;
        }
        let reaches = over.iter().find(|seen| Parts::of([*seen]).reach(oldest));
        let settled = reaches.map(|seen| seen.entry.id).or(first).unwrap_or(next);
        if settled != from {
            Runs::json(&self.folder.join(SETTLED), &settled)?;
        }
        Ok(settled)
    }

    /// The number below which each run is settled; 0 where none says so.
    fn settled(&self) -> u64 {
        let read = Runs::read(&self.folder.join(SETTLED));
        read.unwrap_or_else(|error| {
            tracing::warn!(%error, "co_run::runs::Runs::settled: the runs that are over are read again");
            None
        })
        .unwrap_or(0)
    }

    /// Removes the files of each run of `listed` that was over [`KEPT`] before `now`; one that does not go is left for the next add.
    fn prune(&self, listed: &Listed, now: At) {
        for &id in &listed.ids {
            match self.forget(id, now) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    tracing::warn!(id, %error, "co_run::runs::Runs::prune: a run's files stay")
                }
            }
        }
    }

    /// Removes the files of run `id` where it is over for long enough. False where it was added too lately for that, as
    /// each after it was.
    fn forget(&self, id: u64, now: At) -> Result<bool, RunsError> {
        let seen = self.one(id)?;
        let young = |at: Timestamp| Timestamp::from(now).duration_since(at) < KEPT;
        if young(seen.entry.added.into()) {
            return Ok(false);
        }
        if seen.over_since().is_none_or(young) {
            return Ok(true);
        }
        self.drop_programs(id)?;
        // Its own file goes last: it is what the folder lists a run by.
        for kind in [
            "log",
            mends::KIND,
            "waits",
            reader::READS,
            reader::PRINTED,
            "build",
            "out",
            "next",
            NAMES,
            "lock",
            "json",
        ] {
            let path = self.file(id, kind);
            fs::remove_file(&path)
                .if_there()
                .map_err(RunsError::io(&path))?;
        }
        Ok(true)
    }

    pub(crate) fn write(&self, entry: &Entry) -> Result<(), RunsError> {
        let own = self.file(entry.id, "json");
        let picked = entry.what.picked.as_ref();
        let Some(names) = picked.and_then(PickedTests::beside) else {
            return Runs::json(&own, entry);
        };
        // They go first: a file that tells of names finds them there. They never change.
        let path = self.file(entry.id, NAMES);
        if !path.exists() {
            let bytes = serde_json::to_vec(&names).map_err(RunsError::json(&path))?;
            path.replace_with(&bytes).map_err(RunsError::io(&path))?;
        }
        let entry = Entry {
            what: entry.what.apart(),
            ..entry.clone()
        };
        Runs::json(&own, &entry)
    }

    /// `entry` with the names of its tests, from the file beside its own where they lie there.
    pub(crate) fn named(&self, mut entry: Entry) -> Result<Entry, RunsError> {
        let Some(picked) = entry.what.picked.take_if(|picked| picked.is_apart()) else {
            return Ok(entry);
        };
        let path = self.file(entry.id, NAMES);
        let names = Runs::read::<TestNames>(&path)?;
        let picked = names.and_then(|names| picked.read(&names));
        entry.what.picked = Some(picked.ok_or(RunsError::Names(path))?);
        Ok(entry)
    }

    fn json(path: &Path, document: &impl Serialize) -> Result<(), RunsError> {
        let bytes =
            serde_json::to_vec_pretty(document).map_err(|source| RunsError::Json {
                path: path.to_owned(),
                source,
            })?;
        path.replace_with(&bytes).map_err(RunsError::io(path))
    }

    /// A document of the folder; none where there is no such file.
    fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, RunsError> {
        let Some(bytes) = fs::read(path).if_there().map_err(RunsError::io(path))? else {
            return Ok(None);
        };
        Used::file(bytes.len());
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(RunsError::json(path))
    }

    /// Whether somebody holds the lock at `path`.
    fn held(path: &Path) -> Result<bool, RunsError> {
        while let Some(file) = File::open(path).if_there().map_err(RunsError::io(path))? {
            match file.try_lock_shared() {
                // A run that moves puts a new lock in this one's place, then lets this one go.
                Ok(()) if Runs::stands(path, &file)? => return Ok(false),
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(true),
                Err(TryLockError::Error(source)) => {
                    return Err(RunsError::io(path)(source))
                }
            }
        }
        Ok(false)
    }

    /// Whether `file` is the one at `path` now.
    fn stands(path: &Path, file: &File) -> Result<bool, RunsError> {
        let Some(named) = fs::metadata(path).if_there().map_err(RunsError::io(path))?
        else {
            return Ok(false);
        };
        let open = file.metadata().map_err(RunsError::io(path))?;
        Ok((named.dev(), named.ino()) == (open.dev(), open.ino()))
    }

    /// Waits until nobody holds the lock at `path`.
    fn freed(path: &Path) -> Result<(), RunsError> {
        let Some(file) = File::open(path).if_there().map_err(RunsError::io(path))? else {
            return Ok(());
        };
        file.lock_shared().map_err(RunsError::io(path))
    }

    /// Whether `lock` is the lock file of run `id`.
    pub(crate) fn is_place(&self, id: u64, lock: &File) -> Result<bool, RunsError> {
        Runs::stands(&self.file(id, "lock"), lock)
    }

    /// Whether the process of run `id` lives.
    fn lives(&self, id: u64) -> Result<bool, RunsError> {
        Runs::held(&self.file(id, "lock"))
    }

    /// The file that stands while the script of run `id` waits for a lock of its own.
    pub(crate) fn waits(&self, id: u64) -> PathBuf {
        self.file(id, "waits")
    }

    /// Takes run `id` out as `out` says, with no process to end: the caller holds the queue's order, or is that run's
    /// own process.
    pub(crate) fn put_out(&self, id: u64, out: &Out) -> Result<(), RunsError> {
        Runs::json(&self.file(id, "out"), out)
    }

    /// Who took run `id` out.
    pub(crate) fn taken_out(&self, id: u64) -> Result<Option<Out>, RunsError> {
        Runs::read(&self.file(id, "out"))
    }

    /// Run `id` as it stands now.
    pub fn one(&self, id: u64) -> Result<Seen, RunsError> {
        // The lock is looked at first: a process that ends after this look has written how before it.
        let lives = self.lives(id)?;
        let entry: Entry =
            Runs::read(&self.file(id, "json"))?.ok_or(RunsError::Unknown(id))?;
        // What an ended run left behind, such as a compiler's cache server, takes no place.
        let building =
            !lives && entry.ended.is_none() && Runs::held(&self.file(id, "build"))?;
        let state = match (&entry.end, self.taken_out(id)?) {
            (Some(end), _) => State::Ended(end.clone()),
            (None, Some(out)) => State::Out {
                out,
                building: lives || building,
            },
            (None, None) if !lives => State::Died { building },
            (None, None) if entry.started.is_none() => State::Waiting,
            (None, None) if self.waits(id).exists() => State::AtLock,
            (None, None) => State::Running,
        };
        Ok(Seen {
            entry,
            state,
            alive: lives || building,
        })
    }

    /// The numbers of the runs whose process, or what a dead one started, still lives.
    pub(crate) fn live(&self) -> Result<Vec<u64>, RunsError> {
        let mut live = Vec::new();
        for id in self.ids_from(self.settled())? {
            if self.lives(id)? || Runs::held(&self.file(id, "build"))? {
                live.push(id);
            }
        }
        Ok(live)
    }

    /// The numbers of the folder's runs, in their order.
    fn ids(&self) -> Result<Vec<u64>, RunsError> {
        Ok(self.listed()?.ids)
    }

    /// What one look at the folder finds.
    pub(crate) fn listed(&self) -> Result<Listed, RunsError> {
        let mut listed = Listed::default();
        for file in fs::read_dir(&self.folder).map_err(RunsError::io(&self.folder))? {
            let name = file.map_err(RunsError::io(&self.folder))?.file_name();
            let Some((id, kind)) = name.to_str().and_then(|name| name.split_once('.'))
            else {
                continue;
            };
            let kept = match kind {
                "json" => &mut listed.ids,
                KIND => &mut listed.programs,
                _ => continue,
            };
            kept.extend(id.parse::<u64>());
        }
        listed.ids.sort_unstable();
        Ok(listed)
    }

    /// The numbers of the folder's runs from `from` on, in their order. It looks for each number up to the last one given,
    /// not through the whole folder, which holds the files of every run of a week, unless they are more than [`ONE_BY_ONE`].
    fn ids_from(&self, from: u64) -> Result<Vec<u64>, RunsError> {
        let last = self.last_given()?;
        let Some(last) = last.filter(|last| last.saturating_sub(from) <= ONE_BY_ONE)
        else {
            return Ok(self.ids()?.into_iter().filter(|id| *id >= from).collect());
        };
        Ok((from.max(1)..=last)
            .filter(|id| self.file(*id, "json").exists())
            .collect())
    }

    /// The last number given; none where the file does not say it, as whoever gives a number empties the file before they
    /// write the next.
    fn last_given(&self) -> Result<Option<u64>, RunsError> {
        let path = self.folder.join(ORDER);
        let last = fs::read_to_string(&path)
            .if_there()
            .map_err(RunsError::io(&path))?;
        Ok(last.and_then(|last| last.trim().parse().ok()))
    }

    /// Every run the folder has, by number. A file that does not read is left out with a warning.
    pub fn all(&self) -> Result<Vec<Seen>, RunsError> {
        Ok(self.read_each(self.ids()?))
    }

    /// The runs that wait or go on, among some that are over: all that the order of the next ones hangs on.
    pub fn unsettled(&self) -> Result<Vec<Seen>, RunsError> {
        self.only(self.settled(), |_| true)
    }

    /// The number of the oldest run that waits, goes on, or was added at `since` or later: each run before it is over, and
    /// was added before `since`. It reads the files of those added since alone.
    pub fn begins(&self, since: At) -> Result<u64, RunsError> {
        let settled = self.settled();
        let added = self.added_since(since)?;
        Ok(added
            .last()
            .map_or(settled, |oldest| oldest.id.min(settled)))
    }

    /// The runs added at `since` or later, the newest first, by their files alone. One that does not read is left out with
    /// a warning.
    ///
    /// It goes back from the last number given, and looks through the folder, which holds the files of every run of a week,
    /// only where a number has no file.
    pub fn added_since(&self, since: At) -> Result<Vec<Entry>, RunsError> {
        let mut added = Vec::new();
        let mut next = self.last_given()?;
        while let Some(id) = next {
            match self.entry(id) {
                Ok(Some(entry)) if entry.added >= since => added.push(entry),
                Ok(Some(_)) => return Ok(added),
                Ok(None) => break,
                Err(_) => {}
            }
            next = id.checked_sub(1);
        }
        let mut older = self.ids()?;
        older.retain(|id| next.is_none_or(|next| *id < next));
        let older = older.into_iter().rev();
        let older = older.filter_map(|id| self.entry(id).ok().flatten());
        added.extend(older.take_while(|entry| entry.added >= since));
        Ok(added)
    }

    /// Run `id` by its file alone; none where it has none. That one does not read is logged.
    fn entry(&self, id: u64) -> Result<Option<Entry>, RunsError> {
        Runs::read(&self.file(id, "json")).inspect_err(|error| {
            tracing::warn!(id, %error, "co_run::runs::Runs::entry: a run is left out");
        })
    }

    /// Every run, the newest first, by its file alone, which is read once it is asked for. One that does not read is left
    /// out with a warning.
    pub fn newest(&self) -> Result<impl Iterator<Item = Entry> + use<>, RunsError> {
        let runs = self.clone();
        let read = move |id| runs.entry(id).ok().flatten();
        Ok(self.ids()?.into_iter().rev().filter_map(read))
    }

    /// The newest run in `folder` over exactly the files of `tree` whose command is `words`, among those that passed or
    /// failed. Where `words` run every test of a workspace of cargo, another command that does so counts too. One in another
    /// folder does not count, nor one that keeps to some of its tests. None older than `since` is read. A newer record that
    /// does not read or is gone may be of such a run, so the end is unknown until a run after it passes or fails.
    pub fn last_of(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<LastTest>, RunsError> {
        let asked: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
        let is_every = NamedTests::every(&asked).is_some();
        let fits = |what: &What| {
            what.tree.as_ref().is_some_and(|own| own.as_str() == tree)
                && what.folder == folder
                && what.picked.is_none()
                && (what.command == asked
                    || is_every && NamedTests::every(&what.command).is_some())
        };
        // Read before the folder is: a run added in between is above this number, and not missing below it.
        let last = self.last_given()?;
        let mut above = last.map_or(0, |last| last.saturating_add(1));
        let mut unknown = None;
        for id in self.ids()?.into_iter().rev() {
            // One that is being added has its lock before its record.
            while unknown.is_none() && above > id + 1 {
                above -= 1;
                unknown = (!self.lives(above)?).then_some(above);
            }
            above = id;
            let read = Runs::read::<Entry>(&self.file(id, "json")).unwrap_or_else(|error| {
                tracing::warn!(id, %error, "co_run::runs::Runs::last_of: how a run ended is not known");
                None
            });
            let Some(run) = read else {
                unknown = unknown.or(Some(id));
                continue;
            };
            if run.added < since {
                break;
            }
            let ended = match run.end {
                Some(End::Passed) => LastTest::Passed(id),
                Some(End::Failed(_)) => LastTest::Failed(id),
                Some(
                    End::Moved
                    | End::Unstarted(_)
                    | End::Refused
                    | End::Answered(_)
                    | End::Released
                    | End::Over(_)
                    | End::Silent(_)
                    | End::Cut(_),
                )
                | None => continue,
            };
            if fits(&run.what) {
                return Ok(Some(unknown.map_or(ended, LastTest::Unknown)));
            }
        }
        Ok(None)
    }

    /// How long a run of `what` usually takes here from its turn on: the middle one of the last [`USUAL_OF`] of the same
    /// repository, lane and words that came to an end of their own, quiet ones aside. None with fewer than
    /// [`USUAL_FROM`] of them within the last [`USUAL_BACK`] numbers.
    pub fn usual(&self, what: &What) -> Result<Option<SignedDuration>, RunsError> {
        let what = &what.apart();
        let mut took = Vec::new();
        let ids = self.ids()?;
        let newest = ids.last().copied().unwrap_or_default();
        for id in ids
            .into_iter()
            .rev()
            .take_while(|id| id + USUAL_BACK > newest)
        {
            match Runs::read::<Entry>(&self.file(id, "json")) {
                Ok(entry) => took.extend(entry.and_then(|entry| entry.took_as(what))),
                Err(error) => {
                    tracing::warn!(id, %error, "co_run::runs::Runs::usual: a run is left out")
                }
            }
            if took.len() == USUAL_OF {
                break;
            }
        }
        took.sort_unstable();
        Ok(took
            .get(took.len() / 2)
            .copied()
            .filter(|_| took.len() >= USUAL_FROM))
    }

    /// What the runs that wait or go on, and that their owner goes on after, are for, by the owner's name: a task, with the
    /// row that each names. A run that names no task is left out. `over` is what the caller found over before.
    pub fn queued(&self, over: &mut Over) -> Result<BTreeMap<String, Queued>, RunsError> {
        let seen = self.only(self.settled(), |id| !over.0.contains_key(&id))?;
        seen.iter().for_each(|run| over.keep(run));
        let stands = |state: &State| {
            matches!(state, State::Waiting | State::AtLock | State::Running)
        };
        let of = seen.into_iter().filter(|run| stands(&run.state));
        let of = of
            .map(|run| run.entry.what)
            .filter(|what| what.is_awaited());
        let mut queued: BTreeMap<String, Queued> = BTreeMap::new();
        for what in of {
            if let Some(task) = what.task {
                queued
                    .entry(what.owner)
                    .or_default()
                    .insert((task, what.row));
            }
        }
        Ok(queued)
    }

    /// The runs from number `from` on that `asked` names, as [`Runs::all`] reads them; no other run's file is opened.
    pub fn only(
        &self,
        from: u64,
        asked: impl Fn(u64) -> bool,
    ) -> Result<Vec<Seen>, RunsError> {
        Ok(self.look(from, asked)?.seen)
    }

    /// The same, with the numbers of those that the next look may read.
    pub fn look(
        &self,
        from: u64,
        asked: impl Fn(u64) -> bool,
    ) -> Result<Looked, RunsError> {
        Ok(self.look_at(self.ids_from(from)?.into_iter().filter(|id| asked(*id))))
    }

    /// The runs of `ids`; one that does not read is left out with a warning.
    fn read_each(&self, ids: impl IntoIterator<Item = u64>) -> Vec<Seen> {
        self.look_at(ids).seen
    }

    /// The runs of `ids`, as [`Runs::look`] tells of them.
    fn look_at(&self, ids: impl IntoIterator<Item = u64>) -> Looked {
        let mut looked = Looked::default();
        for id in ids {
            match self.one(id) {
                Ok(seen) => looked.seen.push(seen),
                Err(error) => {
                    tracing::warn!(id, %error, "co_run::runs::Runs::look_at: a run is left out");
                    if matches!(error, RunsError::Io { .. }) {
                        looked.unread.insert(id);
                    }
                }
            }
        }
        looked
    }

    /// Where `mine` stands in a lane of `places`. Two runs of one clone never go at once on this machine, so each clone
    /// that runs or goes first in the lane takes one place, however many runs it has. On another machine each run has a
    /// place apart, and [`Parts::fair`] says whose turn is next. A quiet run goes once no
    /// other one does on this machine. `over` is what `mine` found over before.
    pub fn standing(
        &self,
        mine: &Entry,
        places: NonZeroUsize,
        over: &mut Over,
    ) -> Result<Standing, RunsError> {
        if mine.what.lane == Lane::Clippy {
            return Ok(Standing::Aside);
        }
        let (mut ahead, mut unread) = (Vec::new(), Vec::new());
        let mut taken = BTreeSet::new();
        let mut others = Vec::new();
        let settled = self.settled();
        for id in self
            .ids_from(settled)?
            .into_iter()
            .filter(|id| *id != mine.id)
        {
            if let Some(known) = over.0.get(&id) {
                others.extend(known.clone());
            } else if let Ok(seen) = self.one(id) {
                over.keep(&seen);
                others.push(seen);
            } else if self.lives(id)? && Runs::held(&self.file(id, "build"))? {
                // Its locks alone tell of a run whose file does not read. One that only waits blocks nobody: it may
                // wait for `mine` itself.
                unread.push((id, mine.what.lane));
            }
        }
        let parts = Parts::beside(mine, &others);
        if mine.what.lane == Lane::Away {
            return Ok(Standing::apart(mine, &others, &parts, places, unread));
        }
        // What is held here now, with the lane and the clone of its holder.
        let held: Vec<(Name, Lane, PathBuf)> = others
            .iter()
            .filter(|Seen { entry, alive, .. }| {
                *alive && entry.started.is_some() && entry.what.lane.is_here()
            })
            .filter_map(|Seen { entry, .. }| {
                let held = entry.what.held.clone()?;
                Some((held, entry.what.lane, entry.what.clone.clone()))
            })
            .collect();
        for Seen { entry, alive, .. } in others {
            let same_lane = entry.what.lane == mine.what.lane;
            let alone =
                (entry.what.alone || mine.what.alone) && entry.what.lane.is_here();
            let is_held = mine.what.held.is_some() && entry.what.held == mine.what.held;
            let alone = alone || is_held && same_lane;
            // Those that wait are no bar: one decides at a time, and the next then sees who started.
            let alone = alone
                || (mine.quiet || is_held)
                    && entry.started.is_some()
                    && entry.what.lane.is_here();
            if !alive
                || entry.shut.is_some()
                || !(same_lane || alone)
                || !(entry.started.is_some() || parts.place(&entry) < parts.place(mine))
            {
                continue;
            }
            if entry.started.is_some() {
                // A run started before places were written has the first.
                taken.insert(entry.place.unwrap_or(1));
            }
            ahead.push(Ahead {
                bars: alone || entry.what.clone == mine.what.clone,
                entry,
            });
        }
        // The one that goes last of all comes first.
        ahead.sort_by_key(|Ahead { entry, .. }| {
            Reverse((entry.started.is_none(), parts.place(entry)))
        });
        let lane = |Ahead { entry, .. }: &Ahead| (entry.id, entry.what.lane);
        if !unread.is_empty() {
            // Nobody knows what such a run is, so any end counts.
            unread.extend(ahead.iter().map(lane));
            return Ok(Standing::Behind(unread));
        }
        if let Some(last) = ahead.iter().find(|run| run.bars) {
            let last = lane(last);
            // Once its owner's earlier parts are taken out `mine` is no further part, and goes in front.
            let earlier = |Ahead { entry, .. }: &&Ahead| {
                parts.further(mine)
                    && entry.what.alone
                    && entry.what.owner == mine.what.owner
                    && entry.id != last.0
            };
            let mut before = vec![last];
            before.extend(ahead.iter().filter(earlier).map(lane));
            return Ok(Standing::Behind(before));
        }
        let mut clones = BTreeSet::new();
        // One that waits for a name takes no place before its holder ends. One of the holder's own clone and lane counts for
        // both of them.
        let waits = |Ahead { entry, .. }: &&Ahead| {
            entry.started.is_none()
                && held.iter().any(|(name, lane, clone)| {
                    entry.what.held.as_ref() == Some(name)
                        && (*lane, clone) != (entry.what.lane, &entry.what.clone)
                })
        };
        // Each clone's last run: the clone holds its place until that one is gone.
        let lasts = ahead
            .iter()
            .filter(|run| !waits(run))
            .filter(|run| clones.insert(&run.entry.what.clone));
        let lasts: Vec<_> = lasts.take(places.get()).map(lane).collect();
        if lasts.len() == places.get() {
            // As many clones as there are places, so one of these goes before `mine` does, whatever else ends.
            return Ok(Standing::Behind(lasts));
        }
        let free = (1..=places.get()).find(|place| !taken.contains(place));
        Ok(free.map_or_else(
            || Standing::Behind(ahead.iter().map(lane).collect()),
            Standing::First,
        ))
    }

    /// A try of run `id` on another machine that begins at `at`, for when that runs nothing of it.
    pub(crate) fn shut(&self, id: u64, at: At) -> Result<Shut, RunsError> {
        let newest = self.ids_from(id)?.last().copied().unwrap_or(id);
        let others = self
            .unsettled()?
            .into_iter()
            .filter(|seen| seen.entry.id != id);
        let others =
            others.filter(|seen| seen.state.open() && seen.entry.what.lane == Lane::Away);
        let others = others.map(|seen| seen.entry.id).collect();
        Ok(Shut { at, newest, others })
    }

    /// `tried` as one that ended at `at`: a run that was added meanwhile is one of the others.
    pub(crate) fn refused(&self, tried: Shut, at: At) -> Result<Shut, RunsError> {
        let added = self.ids_from(tried.newest + 1)?;
        let newest = added.last().copied().unwrap_or(tried.newest);
        let mut others = tried.others;
        others.extend(added);
        Ok(Shut { at, newest, others })
    }

    /// Whether the other machine may answer since that try: a run was added, or one of the others ended there.
    pub(crate) fn answers(&self, shut: &Shut) -> Result<bool, RunsError> {
        let newer = !self.ids_from(shut.newest + 1)?.is_empty();
        let ran = |Seen { entry, state, .. }: &Seen| {
            entry.what.lane == Lane::Away
                && matches!(state, State::Ended(End::Passed | End::Failed(_)))
        };
        Ok(newer || self.read_each(shut.others.iter().copied()).iter().any(ran))
    }

    /// Waits until the process of run `id`, and what a dead one started, is gone, or until the run leaves `lane` or
    /// waits for the other machine.
    pub(crate) fn gone(&self, id: u64, lane: Lane) -> Result<(), RunsError> {
        self.left(id, |entry| entry.what.lane != lane || entry.shut.is_some())
    }

    /// Waits until the process of run `id`, and what a dead one started, is gone, or until `moved` holds for it.
    fn left(&self, id: u64, moved: impl Fn(&Entry) -> bool) -> Result<(), RunsError> {
        let path = self.file(id, "lock");
        let Some(lock) = File::open(&path).if_there().map_err(RunsError::io(&path))?
        else {
            return Ok(());
        };
        // Its file is read after the lock is opened: a run that moved between the two shows it here.
        if self.one(id).is_ok_and(|seen| moved(&seen.entry)) {
            return Ok(());
        }
        lock.lock_shared().map_err(RunsError::io(&path))?;
        drop(lock);
        if !self.lives(id)? && self.one(id).is_ok_and(|seen| seen.alive) {
            self.built(id)?;
        }
        Ok(())
    }

    /// Waits until nothing that run `id` started lives.
    pub(crate) fn built(&self, id: u64) -> Result<(), RunsError> {
        Runs::freed(&self.file(id, "build"))
    }

    /// Takes run `id` out: its process and all it started end, by force once they had `grace`, in a command [`GRACE`].
    /// False when something it started goes on, outside its group.
    pub fn take_out(
        &self,
        id: u64,
        out: &Out,
        grace: Duration,
    ) -> Result<bool, RunsError> {
        let order = self.order()?;
        let seen = self.one(id)?;
        if !seen.state.open() {
            return Err(RunsError::Over {
                id,
                state: seen.state,
            });
        }
        // One process does the whole job, so none of its runs goes on without the others.
        let whole: Vec<u64> = [id].into_iter().chain(self.beside(&seen.entry)?).collect();
        for id in &whole {
            self.put_out(*id, out)?;
        }
        drop(order);
        let gone = self.end_group(&seen, grace)?;
        for id in whole {
            let left = self.one(id)?;
            // One that lives on writes its end itself, at its turn.
            if gone && !left.alive {
                self.write_out(left.entry, out)?;
            }
        }
        Ok(gone)
    }

    /// The runs of `command` that `co` itself added and that wait or go on.
    pub fn added_by_co(&self, command: &[&str]) -> Result<Vec<Seen>, RunsError> {
        let mut own = self.unsettled()?;
        own.retain(|Seen { entry, state, .. }| {
            state.open() && entry.what.owner == OURS && entry.what.command == command
        });
        Ok(own)
    }

    /// The runs that the job of `entry` does too, in the order in which it carries them.
    pub fn carried(&self, entry: &Entry) -> Result<Vec<Seen>, RunsError> {
        if entry.what.carries.is_empty() {
            return Ok(Vec::new());
        }
        let mut carried = self.only(entry.id, |id| id != entry.id)?;
        carried.retain(|seen| seen.entry.what.carried_by == Some(entry.id));
        Ok(carried)
    }

    /// The other runs that the job of `entry` does and that are not over.
    fn beside(&self, entry: &Entry) -> Result<Vec<u64>, RunsError> {
        if entry.what.carries.is_empty() && entry.what.carried_by.is_none() {
            return Ok(Vec::new());
        }
        let first = entry.what.carried_by.unwrap_or(entry.id);
        let mut others = self.only(first, |id| id != entry.id)?;
        others.retain(|seen| {
            let is_of_it =
                seen.entry.id == first || seen.entry.what.carried_by == Some(first);
            seen.state.open() && is_of_it
        });
        Ok(others.into_iter().map(|seen| seen.entry.id).collect())
    }

    /// Writes into the file of the run of `entry`, which goes no further, that it ended when `out` was said.
    pub(crate) fn write_out(&self, mut entry: Entry, out: &Out) -> Result<(), RunsError> {
        entry.ended.get_or_insert(out.at);
        self.write(&entry)
    }

    /// Ends the process of the run `seen` with its group, by force once they had `grace`. False when something of it goes on.
    fn end_group(&self, seen: &Seen, grace: Duration) -> Result<bool, RunsError> {
        let id = seen.entry.id;
        // A process that has not written its number yet finds the file at its turn.
        let Some(process) = &seen.entry.process else {
            return Ok(true);
        };
        let Some(group) = Pid::from_raw(process.pid.0) else {
            return Ok(true);
        };
        for signal in [Signal::TERM, Signal::KILL] {
            if !self.one(id)?.alive {
                return Ok(true);
            }
            // What left the group may hold the lock after the group is gone, and its number go to another process.
            if process
                .pid
                .read()
                .is_some_and(|now| now.start() != *process)
            {
                return Ok(false);
            }
            match kill_process_group(group, signal) {
                // One kill misses a child that is being forked.
                Ok(()) if signal == Signal::KILL => group.kill_group(),
                Ok(()) => {}
                // Nobody of the group lives: macOS answers PERM while a dead one is not yet collected.
                Err(Errno::SRCH | Errno::PERM) => return Ok(!self.one(id)?.alive),
                Err(error) => {
                    return Err(RunsError::io(&self.file(id, "lock"))(error.into()))
                }
            }
            let (runs, lane) = (self.clone(), seen.entry.what.lane);
            let (told, gone) = mpsc::channel();
            thread::spawn(move || {
                told.send(runs.left(id, |entry| entry.what.lane != lane))
            });
            if gone.recv_timeout(grace).is_ok() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Place {
    /// The run's number.
    pub fn id(&self) -> u64 {
        self.entry.id
    }

    /// The run, as its process is told of it.
    pub fn entry(&self) -> &Entry {
        &self.entry
    }

    /// Takes the place for this process, which does the work itself and writes the run's output, the file beside the turn.
    pub fn taken(self, runs: &Runs) -> Result<(Turn, File), TurnError> {
        Ok((Turn::take(runs.clone(), self.entry, &self.lock)?, self.log))
    }

    /// Hands the place to a process of its own that outlives this one, in a session of its own: `command` with the
    /// place's lock as its standard input and the run's log as its output. A caller that lives on collects it once dead:
    /// until then its group still takes a signal.
    pub fn hand_to(self, command: &mut Command) -> io::Result<Child> {
        command
            .stdin(Stdio::from(self.lock))
            .stdout(Stdio::from(self.log.try_clone()?))
            .stderr(Stdio::from(self.log))
            .new_session()
            .start_alone()
    }
}
