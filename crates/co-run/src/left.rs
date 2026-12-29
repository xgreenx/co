//! What goes of the copies between the runs. Nothing else removes what a run compiled for the next one.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io::ErrorKind,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::{
    BeginsAnother,
    IfThere as _,
    Repo,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};

use crate::{
    copies::{
        FOLDER,
        OF_COMMIT,
    },
    lanes::Lanes,
    line::Line,
    room::Room,
    runs::{
        Runs,
        RunsError,
    },
    standing::{
        KEPT,
        LeftBehind as _,
        Standing,
    },
};

/// How the name of a copy begins that is on its way out.
const LEAVING: &str = "left-";
/// How long the folder of a request rests unused before it goes with its request: one that was just opened is not known yet.
const RESTS: Duration = Duration::from_secs(60 * 60);

/// Output that may go, and what goes before what: that of the lanes, then of requests, then of main branches, and of each
/// the one that was used longest ago.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Output {
    kind: Kind,
    used: SystemTime,
    folder: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Lane,
    Request,
    Main,
}

/// A folder outside the queue that holds what is compiled anew where it is missing.
#[derive(Clone, Debug)]
pub struct KeptBuild {
    /// It.
    pub folder: PathBuf,
    /// The file that whoever builds there has locked.
    pub lock: PathBuf,
}

impl KeptBuild {
    /// Its lock; none while somebody builds there.
    fn take(&self) -> Result<Option<FileLock>, RunsError> {
        FileLock::try_open(&self.lock).map_err(RunsError::io(&self.lock))
    }

    fn remove(&self) -> Result<(), RunsError> {
        self.folder
            .remove_own()
            .map_err(RunsError::io(&self.folder))
    }
}

impl Runs {
    /// Removes the copies of runs of a commit that no run uses, and gives their folders. One of a kept folder rests again, and
    /// one that was cut off while it was copied goes.
    ///
    /// Each is renamed while the caller holds the queue's order, in which alone a run gets its place, and removed after it:
    /// gigabytes go without a run that waits for them, and one that starts meanwhile lays its copy anew. A folder that does not
    /// go is an error once all others went.
    pub fn clear_left_copies(&self) -> Result<Vec<PathBuf>, RunsError> {
        let copies = self.folder().with_file_name(FOLDER);
        if Runs::filled(&copies)?.is_empty()
            && Runs::halves(&copies, &BTreeSet::new())?.is_empty()
        {
            return Ok(Vec::new());
        }
        let order = self.order()?;
        let used = self.used_copies()?;
        let (mut left, mut leaving) = (Vec::new(), Vec::new());
        // One that stays keeps no other.
        let mut stays = Ok(());
        for name in Runs::filled(&copies)? {
            let folder = copies.join(&name);
            if name.starts_with(LEAVING) {
                leaving.push(folder);
                continue;
            }
            if used.contains(&name) {
                continue;
            }
            // macOS renames no folder that is closed to its owner.
            folder.open_own();
            let standing = Standing::of(&copies, &name);
            if standing.is_of_line() {
                stays = stays.and(standing.leave().map_err(RunsError::io(&folder)));
                continue;
            }
            match Runs::put_aside(&copies, &folder, &name) {
                Ok(gone) => {
                    left.push(folder);
                    leaving.push(gone);
                }
                Err(error) => stays = stays.and(Err(error)),
            }
        }
        for half in Runs::halves(&copies, &used)? {
            match Runs::put_aside(&copies, &half, &format!("half{OF_COMMIT}")) {
                Ok(gone) => {
                    left.push(half);
                    leaving.push(gone);
                }
                Err(error) => stays = stays.and(Err(error)),
            }
        }
        drop(order);
        for folder in leaving {
            stays = stays.and(folder.remove_own().map_err(RunsError::io(&folder)));
        }
        stays.map(|()| left)
    }

    /// Removes the kept folders of the requests of each repository of `open` that it leaves out there, but for one in use or
    /// used lately. Where none is to go, no run is read and the queue's order is not taken.
    pub fn let_requests_go(
        &self,
        open: &BTreeMap<Repo, BTreeSet<u64>>,
    ) -> Result<(), RunsError> {
        let copies = self.folder().with_file_name(FOLDER);
        if Runs::over(&copies, &BTreeSet::new(), open)?.is_empty() {
            return Ok(());
        }
        let order = self.order()?;
        let used = self.used_copies()?;
        let mut leaving = Vec::new();
        // One that stays keeps no other.
        let mut stays = Ok(());
        for (line, folder) in Runs::over(&copies, &used, open)? {
            match Runs::put_line_aside(&copies, &folder, line) {
                Ok(gone) => leaving.push(gone),
                Err(error) => stays = stays.and(Err(error)),
            }
        }
        drop(order);
        for folder in leaving {
            stays = stays.and(folder.remove_own().map_err(RunsError::io(&folder)));
        }
        stays
    }

    /// Has the next run of `line` of `repo` find nothing compiled at each place, and with the main branch each that began as
    /// its copy, and the builds `beside`; gives the folders that went. Refused while a run is at one of them.
    pub fn compile_anew(
        &self,
        repo: &Repo,
        line: Line,
        beside: &[KeptBuild],
    ) -> Result<Vec<PathBuf>, RunsError> {
        let mut locks = Vec::new();
        for build in beside.iter().filter(|build| build.folder.exists()) {
            let busy = || RunsError::Building(build.folder.display().to_string());
            locks.push((build, build.take()?.ok_or_else(busy)?));
        }
        let copies = self.folder().with_file_name(FOLDER);
        let order = self.order()?;
        let used = self.used_copies()?;
        let places = Runs::folders(&copies.join(KEPT))?;
        let named = |place: &Path| {
            let place = place.file_name().unwrap_or_default().to_string_lossy();
            format!("{place}{OF_COMMIT}")
        };
        if let Some(busy) = places
            .iter()
            .map(|place| named(place))
            .find(|name| used.contains(name))
        {
            return Err(RunsError::Building(busy));
        }
        let (mut went, mut leaving) = (Vec::new(), Vec::new());
        for place in places {
            // One of a run that was cut off may stand there.
            let standing = Standing::of(&copies, &named(&place));
            standing.leave().map_err(RunsError::io(&place))?;
            let of_repo = place.join(repo.to_string());
            for (other, folder) in Runs::lines(&of_repo)? {
                if line == Line::Main || other == line {
                    let held = folder.holds_any();
                    leaving.push(Runs::put_line_aside(&copies, &folder, other)?);
                    went.extend(held.then_some(folder));
                }
            }
            if let Line::Request(_) = line
                && of_repo.exists()
            {
                // Where none stands, its next run begins with a copy of the main branch's.
                let empty = of_repo.join(line.name());
                fs::create_dir(&empty).map_err(RunsError::io(&empty))?;
            }
        }
        drop(order);
        for folder in leaving {
            folder.remove_own().map_err(RunsError::io(&folder))?;
        }
        for (build, lock) in locks {
            build.remove()?;
            went.push(build.folder.clone());
            drop(lock);
        }
        Ok(went)
    }

    /// Has output go until the disk holds what a run under `lanes` needs and some more: that of the runs first, then the builds
    /// `beside` at which nobody is.
    pub fn keep_room(
        &self,
        lanes: &Lanes,
        beside: &[KeptBuild],
    ) -> Result<Vec<PathBuf>, RunsError> {
        let room = lanes.room();
        let mut went = self.give_room(room, None)?;
        for build in beside {
            if !build.folder.exists() || !room.is_short(self.folder(), false)? {
                continue;
            }
            if let Some(lock) = build.take()? {
                build.remove()?;
                went.push(build.folder.clone());
                drop(lock);
            }
        }
        Ok(went)
    }

    /// The same under `room`, for the run that `waits` with its kept folder where it has one: no more goes than it needs,
    /// and of the folders at its place all but its own may. A run of a member may not touch what a run of a commit compiled,
    /// and starts where there is room all the same.
    pub(crate) fn give_room(
        &self,
        room: Room,
        waits: Option<&Waiting>,
    ) -> Result<Vec<PathBuf>, RunsError> {
        let copies = self.folder().with_file_name(FOLDER);
        let mut went = Vec::new();
        while copies.exists() && room.is_short(&copies, waits.is_some())? {
            let order = self.order()?;
            let mut used = self.used_copies()?;
            if let Some(waiting) = waits {
                used.remove(&waiting.copy);
            }
            let keeps = waits.and_then(|waiting| waiting.keeps.as_deref());
            let mut may_go = Runs::outputs(&copies, &used)?;
            may_go.retain(|output| Some(output.folder.as_path()) != keeps);
            may_go.sort();
            let Some(first) = may_go.into_iter().next() else {
                break
            };
            let name = match first.kind {
                Kind::Lane => "output".to_owned(),
                Kind::Request | Kind::Main => format!("output{OF_COMMIT}"),
            };
            let gone = match Runs::put_aside(&copies, &first.folder, &name) {
                Err(RunsError::Io { source, .. })
                    if waits.is_some()
                        && source.kind() == ErrorKind::PermissionDenied =>
                {
                    break
                }
                gone => gone?,
            };
            drop(order);
            gone.remove_own().map_err(RunsError::io(&gone))?;
            went.push(first.folder);
        }
        Ok(went)
    }

    /// What may go of `copies` for its room, where no run is at the copies `used`.
    fn outputs(copies: &Path, used: &BTreeSet<String>) -> Result<Vec<Output>, RunsError> {
        let mut outputs = Vec::new();
        for copy in Runs::folders(copies)? {
            let name = copy.file_name().unwrap_or_default().to_string_lossy();
            let target = copy.join("target");
            if !name.ends_with(OF_COMMIT) && !used.contains(&*name) && target.is_dir() {
                outputs.push(Output {
                    kind: Kind::Lane,
                    used: Runs::used_at(&copy),
                    folder: target,
                });
            }
        }
        for rests in Runs::resting(copies, used)? {
            for repo in Runs::of_repos(&rests)? {
                let mut lines = Runs::lines(&repo)?;
                // An empty one says that its next run compiles all.
                lines.retain(|(_, folder)| folder.holds_any());
                outputs.extend(lines.into_iter().map(|(line, folder)| Output {
                    kind: match line {
                        Line::Main => Kind::Main,
                        Line::Request(_) | Line::Other => Kind::Request,
                    },
                    used: Runs::used_at(&folder),
                    folder,
                }));
            }
        }
        Ok(outputs)
    }

    /// The kept folders of `copies` that no run used lately, of the requests that `open` leaves out of their repository, at
    /// each place at which no run is.
    fn over(
        copies: &Path,
        used: &BTreeSet<String>,
        open: &BTreeMap<Repo, BTreeSet<u64>>,
    ) -> Result<Vec<(Line, PathBuf)>, RunsError> {
        let mut over = Vec::new();
        for rests in Runs::resting(copies, used)? {
            for (repo, open) in open {
                let mut lines = Runs::lines(&rests.join(repo.to_string()))?;
                lines.retain(|(line, folder)| {
                    let is_over = match line {
                        Line::Main => false,
                        Line::Request(number) => !open.contains(number),
                        Line::Other => true,
                    };
                    let lately = || {
                        let rested = Runs::used_at(folder).elapsed();
                        rested.is_ok_and(|rested| rested < RESTS)
                    };
                    is_over && !lately()
                });
                over.extend(lines);
            }
        }
        Ok(over)
    }

    /// Where the kept folders of each place rest at which no run is.
    fn resting(
        copies: &Path,
        used: &BTreeSet<String>,
    ) -> Result<Vec<PathBuf>, RunsError> {
        let mut places = Runs::folders(&copies.join(KEPT))?;
        places.retain(|place| {
            let place = place.file_name().unwrap_or_default().to_string_lossy();
            !used.contains(&format!("{place}{OF_COMMIT}"))
        });
        Ok(places)
    }

    /// The folder of each repository in that of a place.
    fn of_repos(rests: &Path) -> Result<Vec<PathBuf>, RunsError> {
        let mut repos = Vec::new();
        for owner in Runs::folders(rests)? {
            repos.extend(Runs::folders(&owner)?);
        }
        Ok(repos)
    }

    /// The copies of kept folders that are not whole, at each place at which no run is.
    fn halves(copies: &Path, used: &BTreeSet<String>) -> Result<Vec<PathBuf>, RunsError> {
        let mut halves = Vec::new();
        for rests in Runs::resting(copies, used)? {
            for repo in Runs::of_repos(&rests)? {
                halves.extend(Runs::folders(&repo)?);
            }
        }
        let is_half = |folder: &PathBuf| {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            name.ends_with(<Path as BeginsAnother>::HALF)
        };
        halves.retain(is_half);
        Ok(halves)
    }

    /// The kept folders in that of a repository.
    fn lines(of_repo: &Path) -> Result<Vec<(Line, PathBuf)>, RunsError> {
        let folders = Runs::folders(of_repo)?.into_iter();
        let lines = folders.filter_map(|folder| {
            let line = Line::named(folder.file_name()?.to_str()?)?;
            Some((line, folder))
        });
        Ok(lines.collect())
    }

    fn folders(folder: &Path) -> Result<Vec<PathBuf>, RunsError> {
        let Some(listed) = fs::read_dir(folder)
            .if_there()
            .map_err(RunsError::io(folder))?
        else {
            return Ok(Vec::new());
        };
        let mut folders = Vec::new();
        for entry in listed {
            let entry = entry.map_err(RunsError::io(folder))?;
            if entry.file_type().map_err(RunsError::io(folder))?.is_dir() {
                folders.push(entry.path());
            }
        }
        Ok(folders)
    }

    /// When a run last began in `copy`: each writes cargo's settings there anew.
    fn used_at(copy: &Path) -> SystemTime {
        let written = |path: &Path| fs::metadata(path)?.modified();
        written(&copy.join(".cargo"))
            .or_else(|_| written(copy))
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }

    /// The same for the kept folder of `line`.
    fn put_line_aside(
        copies: &Path,
        folder: &Path,
        line: Line,
    ) -> Result<PathBuf, RunsError> {
        Runs::put_aside(copies, folder, &format!("{}{OF_COMMIT}", line.name()))
    }

    /// Renames `folder` to one of `copies` that is on its way out, and gives that. The lock of a company keeps from a member
    /// each `name` that ends as that of a commit's run.
    fn put_aside(copies: &Path, folder: &Path, name: &str) -> Result<PathBuf, RunsError> {
        // Another call may still remove the one that went before.
        let gone = (1..)
            .map(|number: u64| copies.join(format!("{LEAVING}{number}-{name}")))
            .find(|path| !path.exists())
            .unwrap_or_else(|| copies.join(LEAVING));
        folder.open_own();
        fs::rename(folder, &gone).map_err(RunsError::io(folder))?;
        Ok(gone)
    }

    /// The names of the copies of runs of a commit in `copies` that hold anything, or that can't be looked into, and of all
    /// that is on its way out.
    fn filled(copies: &Path) -> Result<BTreeSet<String>, RunsError> {
        let Some(listed) = fs::read_dir(copies)
            .if_there()
            .map_err(RunsError::io(copies))?
        else {
            return Ok(BTreeSet::new());
        };
        let mut filled = BTreeSet::new();
        for entry in listed {
            let entry = entry.map_err(RunsError::io(copies))?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let holds = |path: &Path| {
                fs::read_dir(path).if_there().map_or(true, |held| {
                    held.is_some_and(|mut held| held.next().is_some())
                })
            };
            let is_of_commit = name.ends_with(OF_COMMIT) && name != KEPT;
            if name.starts_with(LEAVING) || (is_of_commit && holds(&entry.path())) {
                filled.insert(name);
            }
        }
        Ok(filled)
    }

    /// The names of the copies that a run has now. One whose file does not read may have any, so it is an error.
    fn used_copies(&self) -> Result<BTreeSet<String>, RunsError> {
        let mut used = BTreeSet::new();
        for id in self.live()? {
            let entry = self.one(id)?.entry;
            if entry.started.is_some() {
                used.insert(entry.what.copy_name(entry.place.unwrap_or(1)));
            }
        }
        Ok(used)
    }
}

/// A run that waits at its place for room on the disk.
#[derive(Debug)]
pub(crate) struct Waiting {
    /// The name of its copy, which holds nothing of it yet.
    pub(crate) copy: String,
    /// The kept folder that it is about to build in.
    pub(crate) keeps: Option<PathBuf>,
}
