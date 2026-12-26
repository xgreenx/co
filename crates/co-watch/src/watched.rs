//! What `runs.toml` has watched, as the daemon goes by it: a change of the file is taken as it runs.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        RwLock,
    },
};

use co_core::{
    Build,
    Repo,
    Whole as _,
};
use co_github::MainRow;

use crate::runwatch::{
    RunsFileError,
    Watched,
};

/// The rows of `runs.toml`, as they stood together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchedRows {
    /// The workflows whose runs are read.
    pub runs: Vec<Watched>,
    /// The main branches whose checks are watched.
    pub mains: Vec<MainRow>,
    /// The workflows, by repository and file name, whose runs a manager's order stops.
    pub stops: BTreeSet<(Repo, String)>,
}

/// What a daemon that starts read of the file, each part none where it did not read.
#[derive(Debug, Default)]
pub struct RowsRead {
    /// [`WatchedRows::runs`].
    pub runs: Option<Vec<Watched>>,
    /// [`WatchedRows::mains`].
    pub mains: Option<Vec<MainRow>>,
    /// [`WatchedRows::stops`].
    pub stops: Option<BTreeSet<(Repo, String)>>,
}

impl WatchedRows {
    /// The file's name.
    pub const FILE: &str = "runs.toml";

    /// Those in `build`; none where there is no such file.
    pub fn of(build: &Build) -> Result<WatchedRows, RunsFileError> {
        Ok(WatchedRows {
            runs: Watched::all(build)?,
            mains: MainRow::all(build)?,
            stops: Watched::stops(build)?,
        })
    }
}

/// The rows that count now, shared by the parts that go by them: a clone gives the same ones. The default is a daemon's
/// that watches nothing, whatever the file says.
#[derive(Clone, Debug, Default)]
pub struct LiveRows(Arc<RwLock<Held>>);

#[derive(Debug, Default)]
struct Held {
    rows: Arc<WatchedRows>,
    read: FileRead,
}

/// What a daemon read of the file as it started.
#[derive(Clone, Copy, Debug, Default)]
enum FileRead {
    /// Nothing: it watches nothing.
    #[default]
    Off,
    /// Not all of it.
    Part,
    Whole,
}

/// What became of rows that stand now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TookRows {
    /// They count from now on.
    New,
    /// Nothing changes: they are those that count, or the daemon watches nothing.
    Same,
    /// The daemon started without a part of the file and says so until its next start.
    NeedsStart,
}

impl From<WatchedRows> for LiveRows {
    fn from(rows: WatchedRows) -> LiveRows {
        LiveRows::from(RowsRead {
            runs: Some(rows.runs),
            mains: Some(rows.mains),
            stops: Some(rows.stops),
        })
    }
}

impl From<RowsRead> for LiveRows {
    fn from(RowsRead { runs, mains, stops }: RowsRead) -> LiveRows {
        let read = match runs.is_some() && mains.is_some() && stops.is_some() {
            true => FileRead::Whole,
            false => FileRead::Part,
        };
        let rows = Arc::new(WatchedRows {
            runs: runs.unwrap_or_default(),
            mains: mains.unwrap_or_default(),
            stops: stops.unwrap_or_default(),
        });
        LiveRows(Arc::new(RwLock::new(Held { rows, read })))
    }
}

impl LiveRows {
    /// Those that count now.
    pub fn now(&self) -> Arc<WatchedRows> {
        Arc::clone(&self.0.read().whole().rows)
    }

    /// Goes by `rows` from now on.
    pub fn take(&self, rows: WatchedRows) -> TookRows {
        let mut held = self.0.write().whole();
        match held.read {
            FileRead::Off => TookRows::Same,
            FileRead::Part => TookRows::NeedsStart,
            FileRead::Whole if *held.rows == rows => TookRows::Same,
            FileRead::Whole => {
                held.rows = Arc::new(rows);
                TookRows::New
            }
        }
    }
}
