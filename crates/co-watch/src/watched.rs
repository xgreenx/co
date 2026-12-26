//! What `runs.toml` has watched, as the daemon goes by it: a change of the file is taken as it runs.

use std::sync::{Arc, RwLock};

use co_core::{Build, Whole as _};
use co_github::MainRow;

use crate::runwatch::{RunsFileError, Watched};

/// The rows of `runs.toml`, as they stood together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchedRows {
    /// The workflows whose runs are read.
    pub runs: Vec<Watched>,
    /// The main branches whose checks are watched.
    pub mains: Vec<MainRow>,
}

impl WatchedRows {
    /// The file's name.
    pub const FILE: &str = "runs.toml";

    /// Those in `build`; none where there is no such file.
    pub fn of(build: &Build) -> Result<WatchedRows, RunsFileError> {
        Ok(WatchedRows {
            runs: Watched::all(build)?,
            mains: MainRow::all(build)?,
        })
    }
}

/// The rows that count now, shared by the parts that go by them: a clone gives the same ones.
#[derive(Clone, Debug, Default)]
pub struct LiveRows(Arc<RwLock<Held>>);

#[derive(Debug, Default)]
struct Held {
    rows: Arc<WatchedRows>,
    /// Whether the daemon read the whole file as it started.
    whole: bool,
}

/// What became of rows that stand now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TookRows {
    /// They count from now on.
    New,
    /// They are those that count.
    Same,
    /// The daemon started without a part of the file and says so until its next start, or it watches nothing.
    NeedsStart,
}

impl From<WatchedRows> for LiveRows {
    fn from(rows: WatchedRows) -> LiveRows {
        LiveRows::started(Some(rows.runs), Some(rows.mains))
    }
}

impl LiveRows {
    /// Those of a daemon that starts, each part none where it did not read.
    pub fn started(runs: Option<Vec<Watched>>, mains: Option<Vec<MainRow>>) -> LiveRows {
        let whole = runs.is_some() && mains.is_some();
        let rows = Arc::new(WatchedRows {
            runs: runs.unwrap_or_default(),
            mains: mains.unwrap_or_default(),
        });
        LiveRows(Arc::new(RwLock::new(Held { rows, whole })))
    }

    /// Those that count now.
    pub fn now(&self) -> Arc<WatchedRows> {
        Arc::clone(&self.0.read().whole().rows)
    }

    /// Goes by `rows` from now on.
    pub fn take(&self, rows: WatchedRows) -> TookRows {
        let mut held = self.0.write().whole();
        if !held.whole {
            return TookRows::NeedsStart;
        }
        if *held.rows == rows {
            return TookRows::Same;
        }
        held.rows = Arc::new(rows);
        TookRows::New
    }
}
