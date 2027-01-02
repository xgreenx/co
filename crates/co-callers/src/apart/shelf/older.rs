//! The indexes that the version of co before made: each serves until this one has read the same commits.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    iter,
    path::PathBuf,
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
use crate::index::FORM;

/// The readings that stay, whatever their age.
#[derive(Default)]
pub(crate) struct Needed {
    /// The commits that they are of.
    pub(crate) all: BTreeSet<Sha>,
    /// The files of older makers that still answer for some of them.
    pub(crate) older: BTreeSet<PathBuf>,
}

impl Needed {
    /// Adds `head`, which `shelf` tells of, and the commit that it is compared with.
    pub(crate) fn add(&mut self, shelf: &Shelf, head: &Sha) -> Result<(), ShelfError> {
        let note = match shelf.note(head)? {
            Some(note) => Some(note),
            None => match shelf.older_with(head)? {
                Some(older) => older.note(head)?,
                None => None,
            },
        };
        let base = note.and_then(|note| note.base);
        let serving = shelf.serving(head, base.as_ref())?;
        if !serving.is_own() {
            self.older.insert(serving.path(head));
            self.older
                .extend(base.as_ref().map(|base| serving.bases().path(base)));
        }
        self.all.insert(head.clone());
        self.all.extend(base);
        Ok(())
    }
}

impl Shelf {
    /// The ending of the files that its maker made.
    pub(crate) fn ending(&self) -> String {
        format!(".{FORM}-{}{ENDING}", self.maker)
    }

    /// Whether this program made what it reads, with the features that the settings turn on.
    pub(crate) fn is_own(&self) -> bool {
        self.maker == self.read_by.maker()
    }

    /// Whether its maker read `commit`, and nothing that may pass stood in the way.
    pub(crate) fn is_read(&self, commit: &Sha) -> Result<bool, ShelfError> {
        let passes = |reading| matches!(reading, Reading::None(NoIndex::NotNow { .. }));
        Ok(self.note(commit)?.is_some_and(|note| !passes(note.reading)))
    }

    /// The maker of an index's file called `name`, and its commit; none where it has another form.
    pub(crate) fn made(name: &str) -> Option<(Sha, &str)> {
        let (commit, made) = name.strip_suffix(ENDING)?.split_once('.')?;
        let maker = made.strip_prefix(&format!("{FORM}-"))?;
        Some((commit.parse().ok()?, maker))
    }

    /// The same folder by each other maker whose files lie there, the one that wrote last first.
    pub(crate) fn older(&self) -> Result<Vec<Shelf>, ShelfError> {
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

    /// Whether some maker has the index of `head` and that of the commit that it is compared with.
    pub fn answers(&self, head: &Sha) -> Result<bool, ShelfError> {
        for shelf in iter::once(self.clone()).chain(self.older()?) {
            let Some(note) = shelf.note(head)?.filter(|note| note.has_index()) else {
                continue;
            };
            let bases = shelf.bases();
            if note.base.map_or(Ok(true), |base| bases.holds(&base))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether nothing of the repository was ever read: its main branch was not followed, or no maker has an index of any
    /// commit, and nobody said why the newest one has none.
    pub fn is_new(&self) -> Result<bool, ShelfError> {
        if let Some(newest) = self.main()?
            && self.note(&newest)?.is_some()
        {
            return Ok(false);
        }
        for shelf in iter::once(self.clone()).chain(self.older()?) {
            for commit in shelf.kept(&shelf.ending())?.keys() {
                if shelf.holds(commit)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// The one that answers for `head` and the `base` that it is compared with: this one, or as long as it has not read both,
    /// one of an older maker that has. Both are read from one maker, since what a newer one finds beside an older one is not
    /// what the change brings.
    pub(crate) fn serving(
        &self,
        head: &Sha,
        base: Option<&Sha>,
    ) -> Result<Shelf, ShelfError> {
        let has_base = |shelf: &Shelf| match base {
            Some(base) => shelf.bases().is_read(base),
            None => Ok(true),
        };
        let has_head = self.is_read(head)?;
        if has_head && has_base(self)? {
            return Ok(self.clone());
        }
        let mut last = None;
        for shelf in self.older()? {
            if shelf.holds(head)? {
                if has_base(&shelf)? {
                    return Ok(shelf);
                }
                last = last.or(Some(shelf));
            }
        }
        Ok(last.filter(|_| !has_head).unwrap_or_else(|| self.clone()))
    }

    /// The file of the index of `head`: this one's, else that of the older maker that wrote last; none without one.
    pub(crate) fn last_of(&self, head: &Sha) -> Result<Option<PathBuf>, ShelfError> {
        let shelf = match self.holds(head)? {
            true => Some(self.clone()),
            false => self.older_with(head)?,
        };
        Ok(shelf.map(|shelf| shelf.path(head)))
    }

    /// Lets go of the indexes that this program can't read, and of each older one but those of `needed`, once it has read
    /// main's newest commit, `newest`. Before that the last one of each commit stays too, as far as there is room. That of a
    /// `reviewed` head stays until this program has its own: these are the answer.
    pub(crate) fn drop_older(
        &self,
        needed: &Needed,
        reviewed: &BTreeSet<&Sha>,
        newest: Option<&Sha>,
    ) -> Result<BTreeMap<Sha, Kept>, ShelfError> {
        let main_is_read = match newest {
            Some(newest) => self.is_read(newest)?,
            None => true,
        };
        let mut readings = Vec::new();
        for (name, path) in self.folder.files()? {
            if !name.ends_with(ENDING) || self.is_known(&name) {
                continue;
            }
            match Shelf::made(&name) {
                Some((commit, _)) => {
                    readings.extend(Kept::at(path)?.map(|kept| (kept, commit)));
                }
                None => {
                    fs::remove_file(&path).if_there().map_err(failed(&path))?;
                }
            }
        }
        readings.sort_unstable_by(|one, other| other.cmp(one));
        let mut commits = BTreeSet::new();
        let (mut last, mut judged) = (BTreeMap::new(), BTreeMap::new());
        for (kept, commit) in readings {
            let is_last = commits.insert(commit.clone());
            if needed.older.contains(&kept.path) {
                continue;
            }
            if is_last && reviewed.contains(&commit) && !self.holds(&commit)? {
                judged.insert(commit, kept);
                continue;
            }
            if is_last && !main_is_read {
                last.insert(commit, kept);
            } else {
                fs::remove_file(&kept.path)
                    .if_there()
                    .map_err(failed(&kept.path))?;
            }
        }
        last.make_room(&BTreeSet::new(), MOST)?;
        Ok(judged)
    }
}
