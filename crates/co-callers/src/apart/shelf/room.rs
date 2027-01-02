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
    CommandRunner,
    IfThere as _,
    Replace as _,
    Sha,
};
use co_sys::{
    FileLock,
    OwnFolder as _,
};

use super::{
    Before as _,
    Kept,
    Note,
    Noted as _,
    Packed as _,
    Shelf,
    ShelfError,
    failed,
};
use crate::{
    Asked,
    Index,
    flows::{
        CommitCode,
        FlowName,
    },
};

/// The folder of a shelf's room, below that of the shelf.
pub(crate) const ROOM: &str = "flows";
/// The folder of the rooms of the strangers' requests, each by its number. They stand apart from the shelves of those, in which
/// older versions let each entry go as a file.
pub(crate) const ROOMS_OF_STRANGERS: &str = "flows-of-strangers";
/// The file whose lock whoever brings files holds until an index names them, and whoever lets some go.
const LOCK: &str = "lock";
/// How many bytes the files of all commits may take together before those of one go that no open request needs.
const MOST: u64 = 2 * 1024 * 1024 * 1024;

/// How much of a commit's code lies in a room. Its files go one by one, since commits share them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    Nothing,
    Part,
    Whole,
}

/// The shelves of a repository that may hold the code of a commit, each by its own maker and then by the makers before.
pub struct CodeShelves(Vec<Shelf>);

/// The room, which nobody else changes as long as this stands.
pub(crate) struct CodeRoom {
    folder: PathBuf,
    #[expect(dead_code, reason = "it is held, not read")]
    lock: FileLock,
}

impl Shelf {
    /// Its room, once nobody else has it.
    fn room(&self) -> Result<CodeRoom, ShelfError> {
        let folder = self.code.clone();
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

    /// The code of the functions of `commit`, by the files that its index names; none where it has no index, or one that was made
    /// without that code.
    fn code(&self, commit: &Sha) -> Result<Option<CommitCode>, ShelfError> {
        let index = self.read(commit)?;
        Ok(index
            .and_then(|index| index.flows)
            .map(|flows| CommitCode::read(flows, &self.code)))
    }

    /// How much of the code that `note` names can be read here.
    fn held(&self, note: &Note) -> Result<Held, ShelfError> {
        let mut there = 0;
        for name in note.flows.iter().filter(|name| name.is_read_here()) {
            there += usize::from(self.code.join(name.to_string()).is_there()?);
        }
        Ok(match there {
            0 => Held::Nothing,
            some if some < note.flows.len() => Held::Part,
            _ => Held::Whole,
        })
    }

    /// Whether the settings ask for the code of functions, and a file of it that `commit` names is not here any more.
    pub(crate) fn lacks_code(&self, commit: &Sha) -> Result<bool, ShelfError> {
        if !self.read_by.functions {
            return Ok(false);
        }
        let note = self.note(commit)?.filter(|note| !note.flows.is_empty());
        let held = note.map(|note| self.held(&note)).transpose()?;
        Ok(held.is_some_and(|held| held < Held::Whole))
    }

    /// Lets go of each file in its room that none of its commits names, by whichever version, and where the others take more
    /// than [`MOST`] of those that only the oldest commits beside `needed` name.
    pub(crate) fn sweep(&self, needed: &BTreeSet<Sha>) -> Result<(), ShelfError> {
        // Without the folder there is nothing to let go.
        if !self.code.is_there()? {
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

impl CodeShelves {
    /// Those of `shelves`, which are asked in this order.
    pub fn of(shelves: &[Shelf]) -> Result<CodeShelves, ShelfError> {
        let mut all = Vec::new();
        for shelf in shelves {
            all.push(shelf.clone());
            all.extend(shelf.older()?);
        }
        Ok(CodeShelves(all))
    }

    /// The commit whose code is that of `commit`: of a head that touches none the one that it starts from, else itself.
    pub fn coded_as(&self, commit: &Sha) -> Result<Sha, ShelfError> {
        for shelf in &self.0 {
            let note = shelf.note(commit)?.filter(Note::is_untouched);
            if let Some(base) = note.and_then(|note| note.base) {
                return Ok(base);
            }
        }
        Ok(commit.clone())
    }

    /// All of the code of `commit` itself; none where no shelf has each file that its index names.
    pub fn whole(&self, commit: &Sha) -> Result<Option<CommitCode>, ShelfError> {
        self.holding(commit, Held::Whole)
    }

    /// What is left of the code of `commit` itself, with the crates whose files went among the missing ones.
    pub fn part(&self, commit: &Sha) -> Result<Option<CommitCode>, ShelfError> {
        self.holding(commit, Held::Part)
    }

    /// The code of the nearest commit that has all of it, with that commit: `commit` of the repository at `clone`, or one before
    /// it. Where none has, that of the nearest one with a part.
    pub fn nearest(
        &self,
        clone: &Path,
        commit: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Option<(Sha, CommitCode)>, ShelfError> {
        let mut kept = BTreeSet::new();
        for shelf in &self.0 {
            kept.extend(shelf.kept(&shelf.ending())?.into_keys());
        }
        if kept.is_empty() {
            return Ok(None);
        }
        let asked = Asked {
            clone,
            base: commit.clone(),
            head: commit.clone(),
        };
        let mut before = asked.before(runner)?;
        before.retain(|commit| kept.contains(commit));
        for least in [Held::Whole, Held::Part] {
            for commit in &before {
                if let Some(code) = self.holding(commit, least)? {
                    return Ok(Some((commit.clone(), code)));
                }
            }
        }
        Ok(None)
    }

    /// The code of `commit` from the first shelf that holds at `least` so much of it.
    fn holding(
        &self,
        commit: &Sha,
        least: Held,
    ) -> Result<Option<CommitCode>, ShelfError> {
        for shelf in &self.0 {
            if let Some(note) = shelf.note(commit)?
                && !note.flows.is_empty()
                && shelf.held(&note)? >= least
                && let Some(code) = shelf.code(commit)?
                // A file may go, or read as none, after it was seen.
                && !code.crates.is_empty()
            {
                return Ok(Some(code));
            }
        }
        Ok(None)
    }
}

impl CodeRoom {
    /// Takes in the files that `index` names and its build laid, and answers as [`CodeRoom::take_from`] does.
    pub(crate) fn take_laid(&self, index: &Index) -> BTreeMap<FlowName, String> {
        match &index.staged {
            Some(staged) => self.take(Some(staged.folder()), &index.flow_names()),
            // It was kept before, or its files went on their way.
            None => self.take(None, &index.flow_names()),
        }
    }

    /// Takes in those of `names` that lie in the room of `shelf`. Answers which ones do not come, and why.
    pub(crate) fn take_from(
        &self,
        shelf: &Shelf,
        names: &BTreeSet<FlowName>,
    ) -> BTreeMap<FlowName, String> {
        self.take(Some(&shelf.code), names)
    }

    fn take(
        &self,
        from: Option<&Path>,
        names: &BTreeSet<FlowName>,
    ) -> BTreeMap<FlowName, String> {
        let mut lost = BTreeMap::new();
        for name in names {
            if let Err(error) = self.take_one(from, name) {
                tracing::warn!(%error, "the code of a crate is not kept");
                lost.insert(name.clone(), format!("its file is not kept: {error}"));
            }
        }
        lost
    }

    fn take_one(&self, from: Option<&Path>, name: &FlowName) -> Result<(), ShelfError> {
        let path = self.folder.join(name.to_string());
        if path.is_there()? {
            return Ok(());
        }
        let Some(from) = from else {
            return Err(failed(&path)(ErrorKind::NotFound.into()));
        };
        let from = from.join(name.to_string());
        // On another disk, or one without links.
        if fs::hard_link(&from, &path).is_err() {
            let bytes = fs::read(&from).map_err(failed(&from))?;
            path.replace_synced(&bytes).map_err(failed(&path))?;
        }
        Ok(())
    }

    fn leave(&self, path: &Path) -> Result<(), ShelfError> {
        fs::remove_file(path).if_there().map_err(failed(path))?;
        Ok(())
    }
}
