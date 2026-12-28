//! The indexes that the version of co before made: each serves until this one has read the same commits.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    time::SystemTime,
};

use co_core::{
    IfThere as _,
    Sha,
};

use super::{
    ENDING,
    Kept,
    MOST,
    NoIndex,
    Packed as _,
    Reading,
    Room as _,
    Shelf,
    ShelfError,
    failed,
};
use crate::{
    Asked,
    index::MAKER,
};

/// The form of an index's file. It is raised with each change after which an older file reads no more, or says another thing.
const FORM: u32 = 1;

/// The commits whose readings stay, whatever their age.
#[derive(Default)]
pub(crate) struct Needed {
    /// All of them.
    pub(crate) all: BTreeSet<Sha>,
    /// Those of them that an older index still answers for.
    older: BTreeSet<Sha>,
}

impl Needed {
    /// Adds `head`, which `shelf` tells of, and the commit that it is compared with.
    pub(crate) fn add(&mut self, shelf: &Shelf, head: &Sha) -> Result<(), ShelfError> {
        self.all.insert(head.clone());
        self.all
            .extend(shelf.note(head)?.and_then(|note| note.base));
        if shelf.is_read(head)? {
            return Ok(());
        }
        if let Some(older) = shelf.older_with(head)? {
            let base = older.note(head)?.and_then(|note| note.base);
            for commit in base.into_iter().chain([head.clone()]) {
                self.all.insert(commit.clone());
                self.older.insert(commit);
            }
        }
        Ok(())
    }
}

impl Shelf {
    /// The ending of the files that its maker made.
    pub(crate) fn ending(&self) -> String {
        format!(".{FORM}-{}{ENDING}", self.maker)
    }

    /// Whether this program made what it reads.
    pub(crate) fn is_own(&self) -> bool {
        self.maker == MAKER
    }

    /// Whether its maker read `commit`, and nothing that may pass stood in the way.
    pub(crate) fn is_read(&self, commit: &Sha) -> Result<bool, ShelfError> {
        let passes = |reading| matches!(reading, Reading::None(NoIndex::NotNow { .. }));
        Ok(self.note(commit)?.is_some_and(|note| !passes(note.reading)))
    }

    /// The maker of an index's file called `name`, and its commit; none where it has another form.
    fn made(name: &str) -> Option<(Sha, &str)> {
        let (commit, made) = name.strip_suffix(ENDING)?.split_once('.')?;
        let maker = made.strip_prefix(&format!("{FORM}-"))?;
        Some((commit.parse().ok()?, maker))
    }

    /// The same folder by each other maker whose files lie there, the one that wrote last first.
    fn older(&self) -> Result<Vec<Shelf>, ShelfError> {
        let mut makers: BTreeMap<String, SystemTime> = BTreeMap::new();
        for (name, path) in self.folder.files()? {
            if let Some((_, maker)) = Shelf::made(&name)
                && maker != self.maker
                && let Some(about) =
                    fs::metadata(&path).if_there().map_err(failed(&path))?
            {
                let written = about.modified().map_err(failed(&path))?;
                let last = makers.entry(maker.to_owned()).or_insert(written);
                *last = written.max(*last);
            }
        }
        let mut makers: Vec<_> = makers.into_iter().collect();
        makers.sort_unstable_by(|(_, one), (_, other)| other.cmp(one));
        let by = |(maker, _)| Shelf {
            maker,
            ..self.clone()
        };
        Ok(makers.into_iter().map(by).collect())
    }

    /// The one of [`Shelf::older`] that has the index of `head`.
    pub(crate) fn older_with(&self, head: &Sha) -> Result<Option<Shelf>, ShelfError> {
        for shelf in self.older()? {
            if shelf.holds(head)? {
                return Ok(Some(shelf));
            }
        }
        Ok(None)
    }

    /// Whether it knows `head`, by whichever maker.
    pub(crate) fn knows(&self, head: &Sha) -> Result<bool, ShelfError> {
        Ok(self.note(head)?.is_some() || self.older_with(head)?.is_some())
    }

    /// The one that answers `asked`: this one, or as long as it has not read both commits, one of an older maker that has.
    /// Both are read from one maker, since what a newer one finds beside an older one is not what the change brings.
    pub(crate) fn serving(&self, asked: &Asked<'_>) -> Result<Shelf, ShelfError> {
        let has_head = self.is_read(&asked.head)?;
        if has_head && self.bases().is_read(&asked.base)? {
            return Ok(self.clone());
        }
        let mut older = Vec::new();
        for shelf in self.older()? {
            if shelf.holds(&asked.head)? {
                if shelf.bases().is_read(&asked.base)? {
                    return Ok(shelf);
                }
                older.push(shelf);
            }
        }
        let last = older.into_iter().next().filter(|_| !has_head);
        Ok(last.unwrap_or_else(|| self.clone()))
    }

    /// Lets go of the indexes that this program can't read, and of each older one once its own answers: those of `needed`
    /// as they say, and the others with the first index of main's newest commit, `newest`.
    pub(crate) fn drop_older(
        &self,
        needed: &Needed,
        newest: Option<&Sha>,
    ) -> Result<(), ShelfError> {
        let main_is_read = match newest {
            Some(newest) => self.is_read(newest)?,
            None => true,
        };
        let mut stay: BTreeMap<Sha, Kept> = BTreeMap::new();
        for (name, path) in self.folder.files()? {
            if !name.ends_with(ENDING) || self.is_known(&name) {
                continue;
            }
            let commit = Shelf::made(&name).map(|(commit, _)| commit);
            let serves = |commit: &Sha| !main_is_read || needed.older.contains(commit);
            let kept = match commit.filter(serves) {
                Some(commit) => Kept::at(path.clone())?.map(|kept| (commit, kept)),
                None => None,
            };
            let gone = match kept {
                // Of two the one that was written last serves.
                Some((commit, kept)) => match stay.remove(&commit) {
                    Some(other) => {
                        let (first, last) = match other < kept {
                            true => (other, kept),
                            false => (kept, other),
                        };
                        stay.insert(commit, last);
                        first.path
                    }
                    None => {
                        stay.insert(commit, kept);
                        continue;
                    }
                },
                None => path,
            };
            fs::remove_file(&gone).if_there().map_err(failed(&gone))?;
        }
        stay.make_room(&needed.older, MOST)
    }
}
