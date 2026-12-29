//! The copies that runs of a commit left behind. Such a run empties its copy when it ends; one that is ended from outside,
//! or whose process dies, can't.

use std::{
    collections::BTreeSet,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;
use co_sys::OwnFolder as _;

use crate::{
    copies::{
        FOLDER,
        OF_COMMIT,
    },
    runs::{
        Runs,
        RunsError,
    },
};

/// How the name of a copy begins that is on its way out.
const LEAVING: &str = "left-";

impl Runs {
    /// Removes the copies of runs of a commit that no run uses, and gives their folders.
    ///
    /// Each is renamed while the caller holds the queue's order, in which alone a run gets its place, and removed after it:
    /// gigabytes go without a run that waits for them, and one that starts meanwhile lays its copy anew. A folder that does not
    /// go is an error once all others went.
    pub fn clear_left_copies(&self) -> Result<Vec<PathBuf>, RunsError> {
        let copies = self.folder().with_file_name(FOLDER);
        if Runs::filled(&copies)?.is_empty() {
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
            // Another call may still remove the one that went before.
            let free = (1..)
                .map(|number: u64| copies.join(format!("{LEAVING}{number}-{name}")))
                .find(|path| !path.exists());
            let Some(gone) = free else { continue };
            // macOS renames no folder that is closed to its owner.
            folder.open_own();
            let renamed = fs::rename(&folder, &gone).map_err(RunsError::io(&folder));
            if renamed.is_ok() {
                left.push(folder);
                leaving.push(gone);
            }
            stays = stays.and(renamed);
        }
        drop(order);
        for folder in leaving {
            stays = stays.and(folder.remove_own().map_err(RunsError::io(&folder)));
        }
        stays.map(|()| left)
    }

    /// The names of the copies of runs of a commit in `copies` that hold anything, or that can't be looked into.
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
            if name.ends_with(OF_COMMIT)
                && (name.starts_with(LEAVING) || holds(&entry.path()))
            {
                filled.insert(name);
            }
        }
        Ok(filled)
    }

    /// The names of the copies that a run of a commit has now. One whose file does not read may have any, so it is an error.
    fn used_copies(&self) -> Result<BTreeSet<String>, RunsError> {
        let mut used = BTreeSet::new();
        for id in self.live()? {
            let entry = self.one(id)?.entry;
            if entry.started.is_some() && entry.what.of_commit {
                used.insert(entry.what.copy_name(entry.place.unwrap_or(1)));
            }
        }
        Ok(used)
    }
}
