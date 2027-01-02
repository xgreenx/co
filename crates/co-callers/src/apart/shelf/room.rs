//! The room of a shelf for the code of functions: a file for each crate as it was compiled, which the commits that hold the
//! same share.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fmt::Display,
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
    flows::{
        FlowName,
        NotLaid,
        Staging,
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

    /// Lays the file `name` of its room in `folder` too; false where it has none to lay there.
    pub(crate) fn lends(&self, name: &FlowName, folder: &Path) -> bool {
        let name = name.to_string();
        let (from, to) = (self.code.join(&name), folder.join(&name));
        fs::hard_link(&from, &to)
            // On another disk, or one without links.
            .or_else(|_| to.replace_with(&fs::read(&from)?))
            .is_ok()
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

/// An index that another machine made, once the code of its crates came.
#[derive(Debug)]
pub struct WithCode {
    /// It.
    pub index: Index,
    /// Whether a file was missing there, or not what its name says: the commit may be read anew.
    pub is_astray: bool,
}

impl Index {
    /// The index that another machine made, with the files of its crates' code: those that `shelf` holds, and of the others,
    /// by their names, what `asks` gives in no more than so many bytes. A crate whose file does not come, or is not what its
    /// name says, has no code, and the index says why. Where `asks` fails, the index waits for another try.
    pub fn bringing<E: Display>(
        mut self,
        shelf: &Shelf,
        asks: impl FnOnce(&[String], u64) -> Result<BTreeMap<String, Vec<u8>>, E>,
    ) -> Result<WithCode, ShelfError> {
        let names = self.flow_names();
        if names.is_empty() {
            return Ok(WithCode {
                index: self,
                is_astray: false,
            });
        }
        let folder = tempfile::tempdir().map_err(failed(&env::temp_dir()))?;
        let lacking: BTreeSet<FlowName> = names
            .into_iter()
            .filter(|name| !shelf.lends(name, folder.path()))
            .collect();
        let room = shelf.read_by().limits.facts();
        let asked: Vec<String> = lacking.iter().map(FlowName::to_string).collect();
        let came = match asked.is_empty() {
            true => Ok(BTreeMap::new()),
            false => asks(&asked, room),
        };
        let mut lost = BTreeMap::new();
        let is_astray = match came {
            Ok(came) => {
                let mut staging = Staging::at(folder.path().to_owned(), room);
                for name in lacking {
                    let file = came.get(&name.to_string());
                    if let Err(why) = name.brought(file, &mut staging) {
                        lost.insert(name, why.to_string());
                    }
                }
                !lost.is_empty()
            }
            Err(why) => {
                tracing::warn!(commit = %self.commit, %why, "the code of crates did not come");
                let why = format!("its file did not come: {why}");
                lost.extend(lacking.into_iter().map(|name| (name, why.clone())));
                self = self.waits_on();
                false
            }
        };
        self.lose(&lost);
        Ok(WithCode {
            index: self.laid_in(folder.keep()),
            is_astray,
        })
    }
}

impl FlowName {
    /// Lays the file that it names, whose bytes `came` from another machine.
    fn brought(
        &self,
        came: Option<&Vec<u8>>,
        staging: &mut Staging,
    ) -> Result<(), NotLaid> {
        let bytes = came.ok_or(NotLaid::Gone)?;
        // One of another form has another name too.
        if FlowName::of(bytes) != *self {
            return Err(NotLaid::Another);
        }
        staging.keep(bytes).map(drop)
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
