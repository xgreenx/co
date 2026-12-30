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
use crate::away::Order;

/// How long the copy of a folder may take.
const COPIES: Duration = Duration::from_secs(10 * 60);
/// How the name of a folder's notes ends, and the file in them that a run writes as it begins.
const MADE: &str = ".made";
const BEGUN: &str = "begun";

/// Where a run works.
pub(super) struct Place {
    /// The folder with those of all branches of its repository.
    pub(super) all: PathBuf,
    /// The files.
    pub(super) top: PathBuf,
    /// The notes on what was made there.
    pub(super) made: PathBuf,
    pub(super) lock: PathBuf,
}

impl Place {
    /// That of `order` below the folder `work`.
    pub(super) fn of(work: &Path, order: &Order) -> Place {
        Place::named(&work.join(order.repo.as_str()), &order.line())
    }

    fn named(all: &Path, line: &str) -> Place {
        Place {
            all: all.to_owned(),
            top: all.join(line),
            made: all.join(format!("{line}{MADE}")),
            lock: all.join(format!("{line}.lock")),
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
    pub(super) fn begins(&self, runner: &dyn CommandRunner) -> Result<(), ServerError> {
        if !self.is_whole() {
            let new = self.all.join(".new");
            let new = Place::named(&new, "copy");
            for folder in [&self.top, &self.made, &new.all] {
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
                    let words = ["cp", "-a", "--reflink=auto", "--"].map(str::to_owned);
                    let command = Command::new(words.into_iter().chain(paths), COPIES);
                    runner.run(&command).and_then(|done| done.checked())
                };
                copies(&last.made, &self.made)?;
                // Under its own name only once it is whole.
                fs::create_dir_all(&new.all).map_err(ServerError::at(&new.all))?;
                copies(&last.top, &new.top)?;
                fs::rename(&new.top, &self.top).map_err(ServerError::at(&self.top))?;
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
    pub(super) fn runs(&self) -> Result<(), ServerError> {
        let begun = self.made.join(BEGUN);
        File::create(&begun)
            .map(drop)
            .map_err(ServerError::at(&begun))
    }

    /// Lets its files go for the next run, which begins with another folder's.
    pub(super) fn forgets(&self) {
        let git = self.top.join(".git");
        if let Err(error) = fs::remove_dir_all(&git) {
            tracing::warn!(path = %git.display(), %error, "a folder that takes no files stays as it is");
        }
    }
}
