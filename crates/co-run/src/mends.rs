//! What the compiler of a failed run offered to rewrite by itself: a patch beside the run's output, which its owner puts into
//! the files as they stand by then.

use std::{
    fs,
    path::Path,
};

use co_core::{
    CommandRunner,
    IfThere as _,
};

use crate::{
    away::{
        FILE,
        Git,
        Stays,
    },
    runs::{
        Runs,
        RunsError,
    },
};

/// How a place in a file of a patch begins.
const PLACE: &str = "@@";
/// The ending of the file that holds the patch.
pub(crate) const KIND: &str = "patch";

/// A patch, file by file.
#[derive(Debug, PartialEq, Eq)]
pub struct Mends(Vec<Mend>);

/// What it does to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mend {
    path: String,
    patch: String,
}

/// What became of a patch.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// The files that it was put into, at one place of them at least.
    pub files: Vec<String>,
    /// Those that held all of it already, as after another run that offered the same.
    pub held: Vec<String>,
    /// Those that changed since at a place where it would go, and stay there as they are.
    pub left: Vec<String>,
}

impl Mend {
    /// It, a patch for each place in the file.
    fn places(&self) -> Vec<String> {
        let mut head = String::new();
        let mut places: Vec<String> = Vec::new();
        for line in self.patch.split_inclusive('\n') {
            if line.starts_with(PLACE) {
                places.push(head.clone());
            }
            places.last_mut().unwrap_or(&mut head).push_str(line);
        }
        places
    }
}

impl Runs {
    /// The rewrites that run `id` left; none where its compiler offered none.
    pub fn mends(&self, id: u64) -> Result<Option<Mends>, RunsError> {
        let path = self.file(id, KIND);
        let patch = fs::read_to_string(&path)
            .if_there()
            .map_err(RunsError::io(&path))?;
        Ok(patch.map(|patch| Mends::read(&patch)))
    }

    /// Keeps `patch` for run `id`.
    pub(crate) fn keep_mends(&self, id: u64, patch: &str) -> Result<Mends, RunsError> {
        let path = self.file(id, KIND);
        fs::write(&path, patch).map_err(RunsError::io(&path))?;
        Ok(Mends::read(patch))
    }
}

impl Mends {
    fn read(patch: &str) -> Mends {
        let mut mends: Vec<Mend> = Vec::new();
        for line in patch.split_inclusive('\n') {
            if let Some(paths) = line.strip_prefix(FILE) {
                let path = paths.trim_end().rsplit(" b/").next().unwrap_or_default();
                mends.push(Mend {
                    path: path.to_owned(),
                    patch: String::new(),
                });
            }
            if let Some(mend) = mends.last_mut() {
                mend.patch.push_str(line);
            }
        }
        Mends(mends)
    }

    /// The line that offers them to the owner of run `id`.
    pub fn offer(&self, id: u64) -> String {
        let files: Vec<&str> = self.0.iter().map(|mend| mend.path.as_str()).collect();
        format!(
            "`co run mend {id}` makes the rewrites that the compiler calls safe for what this run compiled, in {}; look at \
             them and commit: an import that only tests or another system need goes too",
            files.join(", ")
        )
    }

    /// Puts them into the files of `clone` as they stand, and commits nothing. A place where one no longer fits
    /// stays as it is.
    pub fn apply(
        &self,
        clone: &Path,
        runner: &dyn CommandRunner,
    ) -> Result<Mended, Stays> {
        let git = Git::of(clone, runner);
        let mut mended = Mended::default();
        let patches = |mends: &[Mend]| -> String {
            mends.iter().map(|mend| mend.patch.as_str()).collect()
        };
        if git.applies(&patches(&self.0))? {
            mended.files = self.0.iter().map(|mend| mend.path.clone()).collect();
            return Ok(mended);
        }
        for mend in &self.0 {
            let (mut put, mut left) = (git.applies(&mend.patch)?, false);
            if !put {
                for place in mend.places() {
                    match git.applies(&place)? {
                        true => put = true,
                        false => left |= !git.has_applied(&place)?,
                    }
                }
            }
            if put {
                mended.files.push(mend.path.clone());
            }
            if left {
                mended.left.push(mend.path.clone());
            }
            if !put && !left {
                mended.held.push(mend.path.clone());
            }
        }
        Ok(mended)
    }
}
