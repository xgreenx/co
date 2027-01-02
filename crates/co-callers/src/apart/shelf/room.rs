//! The room of a shelf for the code of functions: a file for each crate as it was compiled, which the commits that hold the
//! same share.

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
};

use co_core::{
    IfThere as _,
    Replace as _,
    Sha,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};

use super::{
    Kept,
    Noted as _,
    Packed as _,
    Shelf,
    ShelfError,
    failed,
};
use crate::{
    Index,
    flows::FlowName,
};

/// Its folder below that of the shelf.
pub(crate) const ROOM: &str = "flows";
/// The file whose lock whoever brings files holds until an index names them, and whoever lets some go.
const LOCK: &str = "lock";
/// How many bytes the files of all commits may take together before those of one go that no open request needs.
const MOST: u64 = 2 * 1024 * 1024 * 1024;

/// The room, which nobody else changes as long as this stands.
pub(crate) struct CodeRoom {
    folder: PathBuf,
    #[expect(dead_code, reason = "it is held, not read")]
    lock: FileLock,
}

impl Shelf {
    /// Its room, once nobody else has it.
    fn room(&self) -> Result<CodeRoom, ShelfError> {
        let folder = self.folder.join(ROOM);
        folder.make_own().map_err(failed(&folder))?;
        let path = folder.join(LOCK);
        Ok(CodeRoom {
            folder,
            lock: FileLock::open(&path).map_err(failed(&path))?,
        })
    }

    /// Its room, where there are files to bring.
    pub(crate) fn room_for(
        &self,
        names: &BTreeSet<FlowName>,
    ) -> Result<Option<CodeRoom>, ShelfError> {
        (!names.is_empty()).then(|| self.room()).transpose()
    }

    /// Lets go of each file in its room that none of its commits names, by whichever version, and where the others take more
    /// than [`MOST`] of those that only the oldest commits beside `needed` name.
    pub(crate) fn sweep(&self, needed: &BTreeSet<Sha>) -> Result<(), ShelfError> {
        // Without the folder there is nothing to let go.
        if !self.folder.join(ROOM).is_there()? {
            return Ok(());
        }
        let room = self.room()?;
        let mut commits = Vec::new();
        for (name, path) in self.folder.files()? {
            let Some((commit, _)) = Shelf::made(&name) else {
                continue;
            };
            let note = path
                .unpacked()
                .and_then(|file| file.map(|mut file| file.note(&path)).transpose());
            let note = match note {
                // It counts as none wherever it is read.
                Err(error) if error.damaged().is_some() => None,
                note => note?,
            };
            let names = note.map(|note| note.flows).unwrap_or_default();
            if let Some(kept) = Kept::at(path)?.filter(|_| !names.is_empty()) {
                commits.push((needed.contains(&commit), kept, names));
            }
        }
        commits.sort_unstable_by(|one, other| other.cmp(one));
        let mut sizes = BTreeMap::new();
        for (name, path) in room.folder.files()? {
            if name == LOCK {
                continue;
            }
            match name.parse::<FlowName>() {
                Ok(name) => {
                    sizes.extend(Kept::at(path)?.map(|kept| (name, kept.bytes)));
                }
                // One that was cut off on its way.
                Err(_) => room.leave(&path)?,
            }
        }
        let mut stays = BTreeSet::new();
        let mut bytes: u64 = 0;
        for (is_needed, _, names) in &commits {
            let more = names.iter().filter(|name| !stays.contains(name));
            let more: u64 = more.filter_map(|name| sizes.get(name)).sum();
            if *is_needed || bytes.saturating_add(more) <= MOST {
                bytes += more;
                stays.extend(names);
            }
        }
        for name in sizes.keys().filter(|name| !stays.contains(name)) {
            room.leave(&room.folder.join(name.to_string()))?;
        }
        drop(room);
        Ok(())
    }
}

impl CodeRoom {
    /// Takes in the files that `index` names and its build laid.
    pub(crate) fn take_laid(&self, index: &Index) -> Result<(), ShelfError> {
        match &index.staged {
            Some(staged) => self.take(staged, &index.flow_names()),
            None => Ok(()),
        }
    }

    /// Takes in those of `names` that lie in the room of `shelf`.
    pub(crate) fn take_from(
        &self,
        shelf: &Shelf,
        names: &BTreeSet<FlowName>,
    ) -> Result<(), ShelfError> {
        self.take(&shelf.folder.join(ROOM), names)
    }

    /// Takes in those of `names` that lie in the folder `from`. One that is gone there stays away: its crate has no code then.
    fn take(&self, from: &Path, names: &BTreeSet<FlowName>) -> Result<(), ShelfError> {
        for name in names {
            let path = self.folder.join(name.to_string());
            if path.is_there()? {
                continue;
            }
            let from = from.join(name.to_string());
            match fs::hard_link(&from, &path) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    tracing::warn!(file = %from.display(), "a crate's code is gone");
                }
                // On another disk, or one without links.
                Err(_) => {
                    let bytes = fs::read(&from).map_err(failed(&from))?;
                    path.replace_synced(&bytes).map_err(failed(&path))?;
                }
            }
        }
        Ok(())
    }

    fn leave(&self, path: &Path) -> Result<(), ShelfError> {
        fs::remove_file(path).if_there().map_err(failed(path))?;
        Ok(())
    }
}
