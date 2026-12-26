//! The indexes on disk, one file for each commit, the last few alone.

use crate::{Answer, Asked, Index};
use co_core::{Command, CommandRunner, IfThere as _, Refuses, Replace as _, Repo, RunError, Sha};
use co_sys::OwnFolder as _;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How many indexes of a repository stay.
const KEPT: usize = 5;
/// How many commits before a change's base an index may be. Later lines are told by git, but calls that were added
/// since are missing.
const BEHIND: &str = "--max-count=400";
/// How long git may take to list them.
const GIT: Duration = Duration::from_secs(10);
/// The ending of an index's file.
const ENDING: &str = "json";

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

    /// Keeps `index`, and lets go of the oldest beyond the last few.
    pub fn keep(&self, index: &Index) -> Result<(), ShelfError> {
        self.0.make_own().map_err(failed(&self.0))?;
        let path = self.path(index.commit());
        let bytes = serde_json::to_vec(index).map_err(|source| ShelfError::Garbled {
            path: path.clone(),
            source,
        })?;
        path.replace_with(&bytes).map_err(failed(&path))?;
        let mut kept: Vec<(SystemTime, PathBuf)> = self.kept()?.into_values().collect();
        kept.sort_unstable();
        for (_, old) in kept.iter().rev().skip(KEPT) {
            fs::remove_file(old).if_there().map_err(failed(old))?;
        }
        Ok(())
    }

    /// What `asked` reaches, by the index of its base or of the nearest commit before it that has one.
    pub fn reaches(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Answer, ShelfError> {
        let kept = self.kept()?;
        let none = || Answer::NoIndex {
            base: asked.base.clone(),
        };
        if kept.is_empty() {
            return Ok(none());
        }
        let path = match kept.get(asked.base.as_str()) {
            Some((_, path)) => path,
            None => {
                let args = ["rev-list", BEHIND, asked.base.as_str(), "--"];
                let before = runner.run(&Command::git(args, GIT).cwd(asked.clone))?.checked()?;
                let before = String::from_utf8_lossy(&before.stdout).into_owned();
                match before.lines().find_map(|commit| kept.get(commit)) {
                    Some((_, path)) => path,
                    None => return Ok(none()),
                }
            }
        };
        let Some(bytes) = fs::read(path).if_there().map_err(failed(path))? else {
            return Ok(none());
        };
        let index: Index = serde_json::from_slice(&bytes).map_err(|source| ShelfError::Garbled {
            path: path.clone(),
            source,
        })?;
        Ok(index.reaches(asked, runner)?)
    }

    fn path(&self, commit: &Sha) -> PathBuf {
        self.0.join(commit.as_str()).with_extension(ENDING)
    }

    /// The files of the indexes by their commits, each with when it was written.
    fn kept(&self) -> Result<BTreeMap<String, (SystemTime, PathBuf)>, ShelfError> {
        let mut kept = BTreeMap::new();
        let Some(files) = fs::read_dir(&self.0).if_there().map_err(failed(&self.0))? else {
            return Ok(kept);
        };
        for file in files {
            let path = file.map_err(failed(&self.0))?.path();
            let commit = path.file_stem().and_then(|stem| stem.to_str()?.parse::<Sha>().ok());
            if let Some(commit) = commit.filter(|_| path.extension().is_some_and(|ending| ending == ENDING))
                && let Some(about) = fs::metadata(&path).if_there().map_err(failed(&path))?
            {
                let written = about.modified().map_err(failed(&path))?;
                kept.insert(commit.to_string(), (written, path));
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
