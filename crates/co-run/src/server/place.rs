//! The folder of a branch, which stays with all that was built in it, and what stands beside it: a lock, since one run at a time
//! works there, and a folder for the notes on what was made. The file `begun` in that one has the time of the last run, and is
//! missing while the files of a run may be half there.

use std::{
    fs::{
        self,
        File,
    },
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
    Command,
    CommandRunner,
    IfThere as _,
};

use super::ServerError;
use crate::away::{
    Asks,
    Order,
};

/// How long the copy of a folder may take.
const COPIES: Duration = Duration::from_secs(10 * 60);
/// The word by which `cp` has a copy share the blocks of its original where the disk can.
const SHARES: &str = if cfg!(target_os = "macos") {
    "-c"
} else {
    "--reflink=auto"
};
/// How the name of a folder's notes ends, and the file in them that a run writes as it begins.
const MADE: &str = ".made";
/// How the names of its lock and of its half copy end.
const LOCK: &str = ".lock";
const NEW: &str = ".new";
const BEGUN: &str = "begun";
/// The folder of the readings beside those of the owners.
pub(crate) const READINGS: &str = ".lints";

/// Where a run works.
pub(crate) struct Place {
    /// The folder with those of all branches of its repository.
    pub(crate) all: PathBuf,
    /// The files.
    pub(crate) top: PathBuf,
    /// The notes on what was made there.
    pub(crate) made: PathBuf,
    pub(crate) lock: PathBuf,
    /// The files while they are copied from another branch's folder.
    new: PathBuf,
}

impl Place {
    /// That of `order` below the folder `work`. A reading has a folder of its own, so it goes beside the tests of its branch.
    pub(crate) fn of(work: &Path, order: &Order) -> Place {
        let repo = order.repo.as_str();
        let all = match order.asks {
            // No owner's name holds a dot.
            Asks::Read(_) => work.join(READINGS).join(repo.replacen('/', ".", 1)),
            Asks::Run { .. } | Asks::Give(_) | Asks::Forget(_) | Asks::Code(..) => {
                work.join(repo)
            }
        };
        Place::named(&all, &order.line())
    }

    /// Whether `name` is that of what stands beside a branch's folder.
    pub(crate) fn is_beside(name: &str) -> bool {
        [MADE, LOCK, NEW].iter().any(|end| name.ends_with(end))
    }

    fn named(all: &Path, line: &str) -> Place {
        Place {
            all: all.to_owned(),
            top: all.join(line),
            made: all.join(format!("{line}{MADE}")),
            lock: all.join(format!("{line}{LOCK}")),
            new: all.join(format!("{line}{NEW}")),
        }
    }

    /// Whether files were laid in it.
    fn is_whole(&self) -> bool {
        self.top.join(".git").is_dir()
    }

    /// When its last run began; none while its files may be half there.
    fn begun(&self) -> Option<SystemTime> {
        fs::metadata(self.made.join(BEGUN)).ok()?.modified().ok()
    }

    /// Has it ready for the files of a run. A new one begins with what the last run of its repository built, in the newest whole
    /// folder that no run has now.
    pub(crate) fn begins(&self, runner: &dyn CommandRunner) -> Result<(), ServerError> {
        if !self.is_whole() {
            for folder in [&self.top, &self.made, &self.new] {
                fs::remove_dir_all(folder)
                    .if_there()
                    .map_err(ServerError::at(folder))?;
            }
            for last in self.others()? {
                // A run may have taken it since the list was made.
                let Ok(lock) = File::open(&last.lock) else {
                    continue;
                };
                if lock.try_lock_shared().is_err() || last.begun().is_none() {
                    continue;
                }
                let copies = |from: &Path, to: &Path| {
                    let paths = [from, to].map(|path| path.display().to_string());
                    let words = ["cp", "-a", SHARES, "--"].map(str::to_owned);
                    let command = Command::new(words.into_iter().chain(paths), COPIES);
                    runner.run(&command).and_then(|done| done.checked())
                };
                copies(&last.made, &self.made)?;
                // Under its own name only once it is whole.
                copies(&last.top, &self.new)?;
                fs::rename(&self.new, &self.top).map_err(ServerError::at(&self.top))?;
                break;
            }
        }
        fs::create_dir_all(&self.made).map_err(ServerError::at(&self.made))?;
        let begun = self.made.join(BEGUN);
        fs::remove_file(&begun)
            .if_there()
            .map_err(ServerError::at(&begun))?;
        Ok(())
    }

    /// The whole folders beside it, the one that was used last first.
    fn others(&self) -> Result<Vec<Place>, ServerError> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.all).map_err(ServerError::at(&self.all))? {
            let entry = entry.map_err(ServerError::at(&self.all))?;
            let name = entry.file_name();
            let Some(line) = name.to_str().and_then(|name| name.strip_suffix(MADE))
            else {
                continue;
            };
            let place = Place::named(&self.all, line);
            if let Some(begun) = place.begun().filter(|_| place.is_whole()) {
                found.push((begun, place));
            }
        }
        found.sort_by_key(|(begun, _)| std::cmp::Reverse(*begun));
        Ok(found.into_iter().map(|(_, place)| place).collect())
    }

    /// Notes that a run begins on whole files.
    pub(crate) fn runs(&self) -> Result<(), ServerError> {
        let begun = self.made.join(BEGUN);
        File::create(&begun)
            .map(drop)
            .map_err(ServerError::at(&begun))
    }

    /// Lets its files go for the next run, which begins with another folder's.
    pub(crate) fn forgets(&self) {
        let git = self.top.join(".git");
        if let Err(error) = fs::remove_dir_all(&git) {
            tracing::warn!(path = %git.display(), %error, "a folder that takes no files stays as it is");
        }
    }
}
