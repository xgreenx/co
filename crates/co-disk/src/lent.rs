//! Which repositories read the objects of another one, and which work trees stand on one.

use std::{
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Realpath as _,
};

use crate::finished::Holds;

/// A folder of objects that another one reads.
struct Loan {
    lender: PathBuf,
    borrower: PathBuf,
}

impl Loan {
    /// What the repository with the folder `objects` borrows.
    fn of(objects: &Path) -> io::Result<Vec<Loan>> {
        let from = fs::read(objects.join("info/alternates")).if_there()?;
        let from = String::from_utf8_lossy(&from.unwrap_or_default()).into_owned();
        let mut loans = Vec::new();
        for lender in from.lines() {
            if let Some(lender) = fs::canonicalize(objects.join(lender)).if_there()? {
                let borrower = fs::canonicalize(objects)?;
                loans.push(Loan { lender, borrower });
            }
        }
        Ok(loans)
    }
}

/// The folder in which git notes a work tree of a repository.
pub(crate) struct Note(PathBuf);

impl Note {
    /// Those of the repository with the git folder `git`.
    pub(crate) fn all(git: &Path) -> io::Result<Vec<Note>> {
        let notes = fs::read_dir(git.join("worktrees")).if_there()?;
        let notes = notes.into_iter().flatten();
        notes.map(|note| Ok(Note(note?.path()))).collect()
    }

    /// The work tree, where it stands, or is locked because it may be away.
    pub(crate) fn tree(&self) -> io::Result<Option<PathBuf>> {
        let Some(at) = fs::read_to_string(self.0.join("gitdir")).if_there()? else {
            return Ok(None);
        };
        // Git may write the path from the note's own folder on.
        let at = self.0.join(at.trim_end()).realpath();
        let stands = at.try_exists()? || self.0.join("locked").try_exists()?;
        Ok(stands.then(|| at.parent().unwrap_or(&at).to_owned()))
    }

    /// That `tree` stands on a repository, as the owner of that one reads it.
    pub(crate) fn stands(tree: &Path) -> String {
        format!("the work tree {} stands on it", tree.display())
    }
}

/// What repositories lend to others.
pub(crate) struct Lent {
    loans: Vec<Loan>,
    /// The work trees of each.
    notes: Vec<Note>,
}

impl Lent {
    /// What each repository at any depth below `folders` borrows, a bare one too, and which work trees it has. A folder that does
    /// not read is an error: a borrower may stand in it.
    pub(crate) fn below(folders: impl Iterator<Item = PathBuf>) -> io::Result<Lent> {
        let mut left: Vec<PathBuf> = folders.collect();
        let (mut loans, mut notes) = (Vec::new(), Vec::new());
        while let Some(path) = left.pop() {
            let named = |error: io::Error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            };
            if path.file_name() == Some(OsStr::new("objects")) {
                loans.extend(Loan::of(&path).map_err(named)?);
                // Git's own objects are many, and no repository stands among them.
                if path.with_file_name("HEAD").is_file() {
                    continue;
                }
            }
            if path.file_name() == Some(OsStr::new("worktrees"))
                && path.with_file_name("HEAD").is_file()
            {
                let git = path.parent().unwrap_or(&path);
                let git = fs::canonicalize(git).map_err(named)?;
                notes.extend(Note::all(&git).map_err(named)?);
            }
            let entries = fs::read_dir(&path).if_there().map_err(named)?;
            for entry in entries.into_iter().flatten() {
                let entry = entry.map_err(named)?;
                if entry.file_type().map_err(named)?.is_dir() {
                    left.push(entry.path());
                }
            }
        }
        Ok(Lent { loans, notes })
    }

    /// Why somebody outside the folder `top`, a path without links, needs a repository in it, at any depth; none where nobody
    /// does. One inside it goes with it.
    pub(crate) fn needs(&self, top: &Path) -> io::Result<Option<Holds>> {
        let mut loans = self.loans.iter();
        let loan = loans
            .find(|loan| loan.lender.starts_with(top) && !loan.borrower.starts_with(top));
        if let Some(loan) = loan {
            let why = "another clone borrows its objects".to_owned();
            return Ok(Some(Holds::by(why, &loan.borrower)));
        }
        for note in self.notes.iter().filter(|note| note.0.starts_with(top)) {
            if let Some(tree) = note.tree()?.filter(|tree| !tree.starts_with(top)) {
                return Ok(Some(Holds::by(Note::stands(&tree), &tree)));
            }
        }
        Ok(None)
    }
}
