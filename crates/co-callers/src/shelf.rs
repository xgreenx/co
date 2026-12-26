//! The indexes on disk, packed, one file for each commit: those of main of the last days, and one for each branch under review.

use crate::index::FORM;
use crate::{Answer, Asked, Index};
use co_core::{Command, CommandRunner, IfThere as _, Refuses, Replace as _, Repo, RunError, Sha};
use co_sys::OwnFolder as _;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long an index of main stays: a branch may be as old.
const KEPT: Duration = Duration::from_secs(4 * 24 * 60 * 60);
/// How many bytes they may take together; the newest stays whatever it takes.
const MOST: u64 = 256 * 1024 * 1024;
/// How many commits before a change's base an index may be. Later lines are told by git, but calls that were added
/// since are missing.
const BEHIND: &str = "--max-count=4000";
/// How long git may take to list them.
const GIT: Duration = Duration::from_secs(10);
/// The ending of every index's file, whatever its form.
const ENDING: &str = ".gz";

/// The file of an index, in the order in which they were written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    written: SystemTime,
    bytes: u64,
    path: PathBuf,
}

/// The folder of a repository's indexes.
#[derive(Clone, Debug)]
pub struct Shelf(PathBuf);

/// Why the indexes gave no answer.
#[derive(Debug, thiserror::Error)]
pub enum ShelfError {
    /// A file or the folder could not be read or written.
    #[error("{}: {source}", .path.display())]
    File {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file is no index.
    #[error("{} is no index: {source}", .path.display())]
    Garbled {
        /// Which.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Git gave no answer.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl Refuses for ShelfError {}

impl Shelf {
    /// The indexes of `repo` below `state`, the folder of what co keeps between runs.
    pub fn of(state: &Path, repo: &Repo) -> Shelf {
        Shelf(state.join("callers").join(repo.to_string()))
    }

    /// The indexes of branches, which stand apart from those of main.
    fn branches(&self) -> Shelf {
        Shelf(self.0.join("branches"))
    }

    /// Whether it has the index of `commit`, a branch's too.
    pub fn holds(&self, commit: &Sha) -> Result<bool, ShelfError> {
        for path in [self.path(commit), self.branches().path(commit)] {
            if path.try_exists().map_err(failed(&path))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Keeps `index`, one of main, and lets go of those that are too old or take too much room.
    pub fn keep(&self, index: &Index) -> Result<(), ShelfError> {
        self.put(index)?;
        self.drop_other_forms()?;
        let mut kept: Vec<Kept> = self.kept()?.into_values().collect();
        kept.sort_unstable();
        let since = SystemTime::now().checked_sub(KEPT);
        let mut bytes = 0;
        for one in kept.iter().rev() {
            bytes += one.bytes;
            let newest = bytes == one.bytes;
            if !newest && (bytes > MOST || since.is_some_and(|since| one.written < since)) {
                fs::remove_file(&one.path).if_there().map_err(failed(&one.path))?;
            }
        }
        Ok(())
    }

    /// Keeps `index`, one of a branch, until [`Shelf::keep_branches`] lets it go.
    pub fn keep_branch(&self, index: &Index) -> Result<(), ShelfError> {
        self.branches().put(index)
    }

    /// Lets go of the index of each branch whose head is none of `heads`.
    pub fn keep_branches(&self, heads: &BTreeSet<Sha>) -> Result<(), ShelfError> {
        self.branches().drop_other_forms()?;
        for (commit, Kept { path, .. }) in self.branches().kept()? {
            if !heads.contains(&commit) {
                fs::remove_file(&path).if_there().map_err(failed(&path))?;
            }
        }
        Ok(())
    }

    fn put(&self, index: &Index) -> Result<(), ShelfError> {
        self.0.make_own().map_err(failed(&self.0))?;
        let path = self.path(index.commit());
        let bytes = index.written().map_err(|source| ShelfError::Garbled {
            path: path.clone(),
            source,
        })?;
        let mut packed = GzEncoder::new(Vec::new(), Compression::default());
        let packed = packed.write_all(&bytes).and_then(|()| packed.finish());
        path.replace_with(&packed.map_err(failed(&path))?)
            .map_err(failed(&path))
    }

    /// What `asked` reaches, by the index of its head, else of its base or of the nearest commit before that has one.
    pub fn reaches(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Answer, ShelfError> {
        if let Some(index) = self.branches().read(&asked.head)? {
            return Ok(index.reaches(asked, runner)?);
        }
        let index = match self.read(&asked.base)? {
            Some(index) => Some(index),
            None => self.before(asked, runner)?,
        };
        match index {
            Some(index) => Ok(index.reaches(asked, runner)?),
            None => Ok(Answer::NoIndex {
                base: asked.base.clone(),
            }),
        }
    }

    /// The index of the nearest commit before the base that has one.
    fn before(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Option<Index>, ShelfError> {
        let kept = self.kept()?;
        if kept.is_empty() {
            return Ok(None);
        }
        let args = ["rev-list", BEHIND, asked.base.as_str(), "--"];
        let before = runner.run(&Command::git(args, GIT).cwd(asked.clone))?.checked()?;
        let before = String::from_utf8_lossy(&before.stdout).into_owned();
        let mut commits = before.lines().filter_map(|line| line.parse::<Sha>().ok());
        match commits.find(|commit| kept.contains_key(commit)) {
            Some(commit) => self.read(&commit),
            None => Ok(None),
        }
    }

    /// The index of `commit`; none where it is not kept.
    fn read(&self, commit: &Sha) -> Result<Option<Index>, ShelfError> {
        let path = self.path(commit);
        let Some(file) = File::open(&path).if_there().map_err(failed(&path))? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        GzDecoder::new(BufReader::new(file))
            .read_to_end(&mut bytes)
            .map_err(failed(&path))?;
        let index = Index::read(&bytes);
        index.map(Some).map_err(|source| ShelfError::Garbled { path, source })
    }

    fn path(&self, commit: &Sha) -> PathBuf {
        self.0.join(format!("{commit}{}", Shelf::ending()))
    }

    /// The ending of a file that this program reads.
    fn ending() -> String {
        format!(".{FORM}{ENDING}")
    }

    /// Lets go of the files that a program with another form of the index wrote.
    fn drop_other_forms(&self) -> Result<(), ShelfError> {
        for (name, path) in self.files()? {
            if name.ends_with(ENDING) && !name.ends_with(&Shelf::ending()) {
                fs::remove_file(&path).if_there().map_err(failed(&path))?;
            }
        }
        Ok(())
    }

    /// What the folder holds, each with its name.
    fn files(&self) -> Result<Vec<(String, PathBuf)>, ShelfError> {
        let Some(files) = fs::read_dir(&self.0).if_there().map_err(failed(&self.0))? else {
            return Ok(Vec::new());
        };
        files
            .map(|file| {
                let file = file.map_err(failed(&self.0))?;
                Ok((file.file_name().to_string_lossy().into_owned(), file.path()))
            })
            .collect()
    }

    /// The files of the indexes by their commits.
    fn kept(&self) -> Result<BTreeMap<Sha, Kept>, ShelfError> {
        let mut kept = BTreeMap::new();
        for (name, path) in self.files()? {
            let commit = name
                .strip_suffix(&Shelf::ending())
                .and_then(|commit| commit.parse::<Sha>().ok());
            if let Some(commit) = commit
                && let Some(about) = fs::metadata(&path).if_there().map_err(failed(&path))?
            {
                let kept_one = Kept {
                    written: about.modified().map_err(failed(&path))?,
                    bytes: about.len(),
                    path,
                };
                kept.insert(commit, kept_one);
            }
        }
        Ok(kept)
    }
}

/// The error of the file `path`.
fn failed(path: &Path) -> impl FnOnce(io::Error) -> ShelfError {
    let path = path.to_owned();
    move |source| ShelfError::File { path, source }
}
