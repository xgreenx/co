//! Which repositories read the objects of another one.

use std::{
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::IfThere as _;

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

/// The folders of objects from which others borrow.
pub(crate) struct Lent(Vec<Loan>);

impl Lent {
    /// Those that a repository at any depth below `folders` borrows from, a bare one too. A folder that does not read is an
    /// error: a borrower may stand in it.
    pub(crate) fn below(folders: impl Iterator<Item = PathBuf>) -> io::Result<Lent> {
        let mut left: Vec<PathBuf> = folders.collect();
        let mut loans = Vec::new();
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
            let entries = fs::read_dir(&path).if_there().map_err(named)?;
            for entry in entries.into_iter().flatten() {
                let entry = entry.map_err(named)?;
                if entry.file_type().map_err(named)?.is_dir() {
                    left.push(entry.path());
                }
            }
        }
        Ok(Lent(loans))
    }

    /// Whether a repository outside the folder `top` reads `objects`: one inside it goes with it.
    pub(crate) fn to_others(&self, objects: &Path, top: &Path) -> bool {
        let mut loans = self.0.iter();
        loans.any(|loan| loan.lender == objects && !loan.borrower.starts_with(top))
    }
}
